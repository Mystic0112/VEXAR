use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use vexar_core::{self as core, config::Config};
use vexar_ui::{self as ui, Alca};

use crate::{
    autostart::{Autostart, Inicio},
    log::{EventoLog, Log},
};

pub enum Entrada {
    Ui(ui::Comando),
    AlternarCoach,
}

enum Acao {
    Servico(core::Comando),
    Autostart(bool),
    Sair,
}

impl From<ui::Comando> for Acao {
    fn from(comando: ui::Comando) -> Self {
        use ui::Comando as U;
        let comando = match comando {
            U::DefinirAtivo(ativo) => core::Comando::DefinirAtivo(ativo),
            U::DefinirVolume(volume) => core::Comando::DefinirVolume(volume),
            U::DefinirVoz(voz) => core::Comando::DefinirVoz(voz),
            U::TestarVoz => core::Comando::TestarVoz,
            U::DefinirCategoria { id, ligada } => core::Comando::DefinirCategoria { id, ligada },
            U::DefinirIniciarComWindows(ligado) => return Self::Autostart(ligado),
            U::DefinirMinimizarAoFechar(valor) => core::Comando::DefinirMinimizarAoFechar(valor),
            U::Sair => return Self::Sair,
        };
        Self::Servico(comando)
    }
}

fn converter(estado: core::Estado) -> ui::EstadoUi {
    let falas = estado
        .falas
        .into_iter()
        .map(|fala| {
            let nome = estado
                .categorias
                .iter()
                .find(|categoria| categoria.id == fala.categoria)
                .map_or("Geral", |categoria| categoria.nome.as_str());
            ui::Fala {
                hora: fala.hora,
                categoria: nome.into(),
                texto: fala.texto,
            }
        })
        .collect();
    ui::EstadoUi {
        conexao: match estado.conexao {
            core::Conexao::Desconectado => ui::Conexao::Desconectado,
            core::Conexao::ClienteAberto => ui::Conexao::ClienteAberto,
            core::Conexao::EmPartida => ui::Conexao::EmPartida,
        },
        tempo_jogo: estado.tempo_jogo,
        campeao: estado.campeao,
        ativo: estado.ativo,
        volume: estado.volume,
        vozes: estado.vozes,
        voz: estado.voz,
        categorias: estado
            .categorias
            .into_iter()
            .map(|categoria| ui::Categoria {
                id: categoria.id,
                nome: categoria.nome,
                ligada: categoria.ligada,
            })
            .collect(),
        falas,
        iniciar_com_windows: estado.iniciar_com_windows,
        minimizar_ao_fechar: estado.minimizar_ao_fechar,
        erro: estado.erro,
    }
}

pub struct Ponte {
    pub alca: Alca,
    pub ativo: Arc<AtomicBool>,
    pub tem_bandeja: bool,
    pub erro_config: Option<String>,
    pub log: Log,
}

impl Ponte {
    pub fn iniciar(
        self,
        config: Config,
        registro: impl Autostart + Send + 'static,
        entradas: Receiver<Entrada>,
    ) -> io::Result<JoinHandle<()>> {
        thread::Builder::new()
            .name("vexar-ponte".into())
            .spawn(move || self.executar(config, registro, entradas))
    }

    fn executar(self, config: Config, registro: impl Autostart, entradas: Receiver<Entrada>) {
        let (mut inicio, erro_inicial) = Inicio::novo(registro);
        if erro_inicial.is_some() {
            self.log.registrar(EventoLog::FalhaAutostart);
        }
        let mut erro_app = erro_inicial.map(str::to_owned);
        let servico = core::iniciar(config);
        let mut ultimo_estado = None;
        let mut publicado = None;
        let mut forcar = false;
        loop {
            if let Some(estado) = servico.estados().try_iter().last() {
                self.ativo.store(estado.ativo, Ordering::Relaxed);
                ultimo_estado = Some(converter(estado));
            }
            if let Some(mut estado) = ultimo_estado.clone() {
                estado.iniciar_com_windows = inicio.ligado();
                estado.minimizar_ao_fechar &= self.tem_bandeja;
                estado.erro = erro_app
                    .clone()
                    .or_else(|| self.erro_config.clone())
                    .or_else(|| {
                        (!self.tem_bandeja).then(|| {
                            "Bandeja indisponível. Fechar a janela encerra o VEXAR.".into()
                        })
                    })
                    .or(estado.erro);
                if forcar || publicado.as_ref() != Some(&estado) {
                    self.alca.atualizar(estado.clone());
                    publicado = Some(estado);
                    forcar = false;
                }
            }
            let acao = match entradas.recv_timeout(Duration::from_millis(40)) {
                Ok(Entrada::Ui(comando)) => Acao::from(comando),
                Ok(Entrada::AlternarCoach) => Acao::Servico(core::Comando::DefinirAtivo(
                    !self.ativo.load(Ordering::Relaxed),
                )),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            match acao {
                Acao::Sair => break,
                Acao::Autostart(novo) => {
                    erro_app = inicio.definir(novo).err().map(|_| {
                        self.log.registrar(EventoLog::FalhaAutostart);
                        "Falha ao alterar a inicialização automática. Confira as permissões da sua conta e tente novamente.".into()
                    });
                    forcar = true;
                }
                Acao::Servico(core::Comando::DefinirMinimizarAoFechar(true))
                    if !self.tem_bandeja =>
                {
                    forcar = true;
                }
                Acao::Servico(comando) => {
                    erro_app = servico.enviar(comando).err().map(|erro| {
                        self.log.registrar(EventoLog::FalhaServico);
                        erro.to_string()
                    });
                }
            }
        }
        self.alca.encerrar();
        if servico.encerrar().is_err() {
            self.log.registrar(EventoLog::FalhaServico);
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn nomes_das_falas_vem_das_categorias_do_servico() {
        let estado = core::Estado {
            conexao: core::Conexao::EmPartida,
            tempo_jogo: "10:00".into(),
            campeao: "Bruma".into(),
            ativo: true,
            volume: 42,
            vozes: vec!["padrao".into()],
            voz: "padrao".into(),
            categorias: vec![core::servico::Categoria {
                id: "objetivo".into(),
                nome: "Objetivos".into(),
                ligada: true,
            }],
            falas: vec![core::Fala {
                hora: "09:59".into(),
                categoria: "objetivo".into(),
                texto: "Confira o rio.".into(),
            }],
            iniciar_com_windows: false,
            minimizar_ao_fechar: true,
            erro: None,
        };
        let ui = converter(estado);
        assert_eq!(ui.conexao, ui::Conexao::EmPartida);
        assert_eq!(ui.campeao, "Bruma");
        assert_eq!(ui.volume, 42);
        assert_eq!(ui.falas[0].categoria, "Objetivos");
    }

    #[test]
    fn roteia_config_sistema_ao_adaptador_e_coach_ao_servico() {
        assert!(matches!(
            Acao::from(ui::Comando::DefinirIniciarComWindows(true)),
            Acao::Autostart(true)
        ));
        assert!(matches!(
            Acao::from(ui::Comando::DefinirAtivo(true)),
            Acao::Servico(core::Comando::DefinirAtivo(true))
        ));
        assert!(matches!(Acao::from(ui::Comando::Sair), Acao::Sair));
    }
}
