use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use vexar_ui::{Categoria, Comando, Conexao, EstadoUi, Fala, Ui};

fn categorias_iniciais() -> Vec<Categoria> {
    vec![
        Categoria {
            id: "objectives".to_string(),
            nome: "Objetivos".to_string(),
            ligada: true,
        },
        Categoria {
            id: "kill".to_string(),
            nome: "Abates".to_string(),
            ligada: true,
        },
        Categoria {
            id: "build".to_string(),
            nome: "Itens".to_string(),
            ligada: true,
        },
        Categoria {
            id: "champion_tip".to_string(),
            nome: "Seu campeão".to_string(),
            ligada: true,
        },
        Categoria {
            id: "enemy_tip".to_string(),
            nome: "Oponente".to_string(),
            ligada: false,
        },
        Categoria {
            id: "mental".to_string(),
            nome: "Mental".to_string(),
            ligada: true,
        },
        Categoria {
            id: "tips".to_string(),
            nome: "Dicas".to_string(),
            ligada: true,
        },
        Categoria {
            id: "enemy_jungler".to_string(),
            nome: "Jungler inimigo".to_string(),
            ligada: true,
        },
        Categoria {
            id: "map".to_string(),
            nome: "Mapa".to_string(),
            ligada: true,
        },
        Categoria {
            id: "vision".to_string(),
            nome: "Visão".to_string(),
            ligada: true,
        },
        Categoria {
            id: "lane".to_string(),
            nome: "Sua rota".to_string(),
            ligada: true,
        },
        Categoria {
            id: "champ_select".to_string(),
            nome: "Seleção".to_string(),
            ligada: true,
        },
        Categoria {
            id: "system".to_string(),
            nome: "Sistema".to_string(),
            ligada: true,
        },
    ]
}

fn main() -> Result<(), slint::PlatformError> {
    let estado = Arc::new(Mutex::new(EstadoUi {
        conexao: Conexao::Desconectado,
        tempo_jogo: String::new(),
        campeao: String::new(),
        ativo: true,
        volume: 75,
        vozes: vec![
            "padrao".to_string(),
            "roberta".to_string(),
            "fun".to_string(),
        ],
        voz: "padrao".to_string(),
        categorias: categorias_iniciais(),
        falas: Vec::new(),
        iniciar_com_windows: false,
        minimizar_ao_fechar: false,
        erro: None,
    }));

    let alca_compartilhada: Arc<Mutex<Option<vexar_ui::Alca>>> = Arc::new(Mutex::new(None));

    let estado_cb = Arc::clone(&estado);
    let alca_cb = Arc::clone(&alca_compartilhada);

    let ui = Ui::nova(move |cmd| {
        println!("[demo] comando recebido: {cmd:?}");
        let mut deve_encerrar = false;
        let proximo = {
            let mut e = estado_cb.lock().expect("estado corrompido");
            match cmd {
                Comando::DefinirAtivo(v) => e.ativo = v,
                Comando::DefinirVolume(v) => e.volume = v,
                Comando::DefinirVoz(v) => e.voz = v,
                Comando::TestarVoz => {
                    let fala = Fala {
                        hora: if e.tempo_jogo.is_empty() {
                            "00:00".to_string()
                        } else {
                            e.tempo_jogo.clone()
                        },
                        categoria: "Teste de voz".to_string(),
                        texto: format!("Teste de áudio com a voz {} em {}%.", e.voz, e.volume),
                    };
                    e.falas.insert(0, fala);
                    e.falas.truncate(50);
                }
                Comando::DefinirCategoria { id, ligada } => {
                    if let Some(cat) = e.categorias.iter_mut().find(|c| c.id == id) {
                        cat.ligada = ligada;
                    }
                }
                Comando::DefinirIniciarComWindows(v) => e.iniciar_com_windows = v,
                Comando::DefinirMinimizarAoFechar(v) => e.minimizar_ao_fechar = v,
                Comando::Sair => {
                    deve_encerrar = true;
                }
            }
            e.clone()
        };

        if let Some(alca) = alca_cb.lock().expect("alça corrompida").as_ref() {
            if deve_encerrar {
                println!("[demo] encerrando interface");
                alca.encerrar();
            } else {
                alca.atualizar(proximo);
            }
        }
    })?;

    let alca = ui.alca();
    *alca_compartilhada.lock().expect("alça corrompida") = Some(alca.clone());

    if let Ok(inicial) = estado.lock() {
        alca.atualizar(inicial.clone());
    }

    let estado_bg = Arc::clone(&estado);
    let alca_bg = alca.clone();
    thread::spawn(move || {
        let mut passo: usize = 0;
        loop {
            thread::sleep(Duration::from_secs(4));
            passo = (passo + 1) % 4;

            let snapshot = {
                let mut e = estado_bg.lock().expect("estado corrompido");
                match passo {
                    0 => {
                        e.conexao = Conexao::Desconectado;
                        e.campeao.clear();
                        e.tempo_jogo.clear();
                        e.erro = None;
                        e.falas.clear();
                    }
                    1 => {
                        e.conexao = Conexao::ClienteAberto;
                        e.campeao.clear();
                        e.tempo_jogo.clear();
                        e.erro = None;
                    }
                    2 => {
                        e.conexao = Conexao::EmPartida;
                        e.campeao = "Ahri".to_string();
                        e.tempo_jogo = "12:34".to_string();
                        e.erro = None;
                        e.falas = vec![
                            Fala {
                                hora: "12:34".to_string(),
                                categoria: "Objetivos".to_string(),
                                texto: "Dragão nasce em 45 segundos. Empurre a onda do meio antes de rotacionar, limpe a visão perto do arbusto do rio inferior e aguarde o jungler aliado chegar para iniciar sem perder prioridade nas rotas laterais.".to_string(),
                            },
                            Fala {
                                hora: "10:18".to_string(),
                                categoria: "Itens".to_string(),
                                texto: "Você tem ouro suficiente para fechar o primeiro item completo na próxima volta à base.".to_string(),
                            },
                            Fala {
                                hora: "08:40".to_string(),
                                categoria: "Jungler inimigo".to_string(),
                                texto: "Jungler inimigo apareceu na parte superior; janela segura para pressionar o meio.".to_string(),
                            },
                            Fala {
                                hora: "07:52".to_string(),
                                categoria: "Seu campeão".to_string(),
                                texto: "Guarde o Encanto para punir o avanço do caçador inimigo na rota do meio.".to_string(),
                            },
                            Fala {
                                hora: "05:15".to_string(),
                                categoria: "Visão".to_string(),
                                texto: "Coloque uma sentinela na entrada da selva inferior antes de avançar a próxima onda.".to_string(),
                            },
                        ];
                    }
                    _ => {
                        e.conexao = Conexao::EmPartida;
                        e.campeao = "Ahri".to_string();
                        e.tempo_jogo = "14:02".to_string();
                        e.erro = Some(
                            "Falha ao abrir o pacote de voz local. Verifique se o arquivo .pak ainda está acessível."
                                .to_string(),
                        );
                    }
                }
                e.clone()
            };

            alca_bg.atualizar(snapshot);
        }
    });

    ui.executar()
}
