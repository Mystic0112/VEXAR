#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod bandeja;
#[cfg(windows)]
mod instancia;
#[cfg(windows)]
mod log;
#[cfg(windows)]
mod ponte;

#[cfg(not(windows))]
fn main() {
    eprintln!("O VEXAR está disponível para Windows.");
}

#[cfg(windows)]
mod aplicativo {
    use std::{
        env, io,
        path::Path,
        process::ExitCode,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };

    use thiserror::Error;
    use vexar_core::config::{Config, ErroConfig, caminho_padrao};
    use vexar_ui::{Comando, EstadoUi, Ui};

    use crate::{
        autostart::RegistroWindows,
        bandeja::{Acao, Bandeja},
        instancia::{Instancia, mostrar_erro, trazer_janela},
        log::{EventoLog, Log},
        ponte::{Entrada, Ponte},
    };

    #[derive(Debug, Error)]
    enum ErroApp {
        #[error("Falha ao verificar a instância do VEXAR. Tente abrir novamente.")]
        Instancia(#[source] io::Error),
        #[error("Falha ao identificar o executável do VEXAR. Confira a instalação.")]
        Executavel(#[source] io::Error),
        #[error("Falha ao abrir a janela do VEXAR. Confira a sessão do Windows.")]
        Interface(#[from] slint::PlatformError),
        #[error("Falha ao iniciar a integração com o serviço. Tente abrir novamente.")]
        Ponte(#[source] io::Error),
        #[error("O serviço do VEXAR foi interrompido. Tente abrir novamente.")]
        Encerramento,
    }

    pub fn main() -> ExitCode {
        let caminho = caminho_padrao();
        let log = Log::novo(
            caminho
                .as_ref()
                .ok()
                .and_then(|p| p.parent())
                .map(Path::to_path_buf),
        );
        match executar(&log, caminho) {
            Ok(()) => ExitCode::SUCCESS,
            Err(erro) => {
                log.registrar(EventoLog::FalhaInicio);
                mostrar_erro(&erro.to_string());
                ExitCode::FAILURE
            }
        }
    }

    fn executar(log: &Log, caminho: Result<std::path::PathBuf, ErroConfig>) -> Result<(), ErroApp> {
        let Some(instancia) = Instancia::abrir().map_err(ErroApp::Instancia)? else {
            return Ok(());
        };
        let executavel = env::current_exe().map_err(ErroApp::Executavel)?;
        log.registrar(EventoLog::Inicio);
        let (config, erro_config) = carregar_config(caminho, log);
        let iniciar_minimizado = env::args_os().skip(1).any(|arg| arg == "--minimizado");

        let (enviar, entrada) = mpsc::channel();
        let comandos_ui = enviar.clone();
        let ui = Ui::nova(move |comando| {
            let _ = comandos_ui.send(Entrada::Ui(comando));
        })?;
        let alca = ui.alca();
        let mut bandeja = Bandeja::nova(config.ativo).ok();
        let tem_bandeja = bandeja.is_some();
        if !tem_bandeja {
            log.registrar(EventoLog::FalhaBandeja);
        }
        if !tem_bandeja || !config.minimizar_ao_fechar {
            alca.atualizar(EstadoUi {
                minimizar_ao_fechar: false,
                ..EstadoUi::default()
            });
        }
        let ativo = Arc::new(AtomicBool::new(config.ativo));
        let ponte = Ponte {
            alca: alca.clone(),
            ativo: Arc::clone(&ativo),
            tem_bandeja,
            erro_config,
            log: log.clone(),
        }
        .iniciar(config, RegistroWindows(executavel), entrada)
        .map_err(ErroApp::Ponte)?;

        let comandos_bandeja = enviar.clone();
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(100),
            move || {
                if instancia.pediu_abertura() {
                    trazer_janela(&alca);
                }
                if let Some(bandeja) = &mut bandeja {
                    bandeja.refletir(ativo.load(Ordering::Relaxed));
                    for acao in bandeja.acoes() {
                        match acao {
                            Acao::Abrir => trazer_janela(&alca),
                            Acao::AlternarCoach => {
                                let _ = comandos_bandeja.send(Entrada::AlternarCoach);
                            }
                            Acao::Sair => {
                                let _ = comandos_bandeja.send(Entrada::Ui(Comando::Sair));
                                break;
                            }
                        }
                    }
                }
            },
        );
        // Ui::executar mostra a janela de imediato. O loop do Slint também
        // funciona com a janela oculta quando a bandeja está disponível.
        let executou = if iniciar_minimizado && tem_bandeja {
            slint::run_event_loop_until_quit()
        } else {
            ui.executar()
        };
        timer.stop();
        let _ = enviar.send(Entrada::Ui(Comando::Sair));
        let encerrou = ponte.join().map_err(|_| ErroApp::Encerramento);
        drop(timer);
        drop(ui);
        log.registrar(EventoLog::Saida);
        executou?;
        encerrou
    }

    fn carregar_config(
        caminho: Result<std::path::PathBuf, ErroConfig>,
        log: &Log,
    ) -> (Config, Option<String>) {
        let resultado = match caminho {
            Ok(caminho) => {
                Config::carregar(&caminho).map_err(|erro| format!("{}: {erro}", caminho.display()))
            }
            Err(erro) => Err(erro.to_string()),
        };
        match resultado {
            Ok(config) => (config, None),
            Err(erro) => {
                log.registrar(EventoLog::ConfigInvalida);
                (Config::default(), Some(erro))
            }
        }
    }

    #[cfg(test)]
    mod testes {
        use super::*;

        #[test]
        fn configuracao_invalida_carrega_padroes_e_preserva_o_arquivo() {
            let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
            let caminho = pasta.path().join("config.toml");
            std::fs::write(&caminho, "volume = [").unwrap();
            let (config, erro) = carregar_config(Ok(caminho.clone()), &Log::novo(None));
            assert_eq!(config, Config::default());
            assert!(erro.unwrap().contains("TOML inválido"));
            assert_eq!(std::fs::read_to_string(caminho).unwrap(), "volume = [");
        }
    }
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    aplicativo::main()
}
