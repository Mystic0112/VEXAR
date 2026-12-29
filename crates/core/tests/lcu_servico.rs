use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use vexar_core::{
    Comando, Conexao,
    config::Config,
    lcu::{Fase, FonteLcu, LeituraLcu},
    riot::{ErroRiot, Fonte, Snapshot},
    servico::iniciar_com_fontes,
};

struct LiveVazio;
impl Fonte for LiveVazio {
    fn snapshot(&mut self) -> Result<Option<Snapshot>, ErroRiot> {
        Ok(None)
    }
}

struct LcuLento {
    pronto: mpsc::Sender<()>,
    continuar: mpsc::Receiver<()>,
}

impl FonteLcu for LcuLento {
    fn leitura(&mut self) -> LeituraLcu {
        let _ = self.pronto.send(());
        let _ = self.continuar.recv_timeout(Duration::from_secs(3));
        LeituraLcu {
            aberto: true,
            fase: Some(Fase::Lobby),
            sessao: None,
        }
    }
}

#[test]
fn lcu_em_andamento_nao_trava_comandos_do_servico() {
    let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let config = Config {
        pasta_vozes: pasta.path().join("vozes"),
        pasta_dados: pasta.path().join("dados"),
        ..Config::default()
    };
    let (pronto, consultando) = mpsc::channel();
    let (liberar, continuar) = mpsc::channel();
    let handle = iniciar_com_fontes(
        config,
        pasta.path().join("config.toml"),
        LiveVazio,
        LcuLento { pronto, continuar },
    );
    consultando.recv_timeout(Duration::from_secs(2)).unwrap();
    handle.enviar(Comando::DefinirVolume(37)).unwrap();
    let ate = Instant::now() + Duration::from_secs(1);
    let mut atualizou = false;
    while let Ok(estado) = handle
        .estados()
        .recv_timeout(ate.saturating_duration_since(Instant::now()))
    {
        if estado.volume == 37 {
            atualizou = true;
            break;
        }
    }
    liberar.send(()).unwrap();
    drop(liberar);
    assert!(atualizou);
    let ate = Instant::now() + Duration::from_secs(2);
    let aberto = std::iter::from_fn(|| {
        handle
            .estados()
            .recv_timeout(ate.saturating_duration_since(Instant::now()))
            .ok()
    })
    .any(|estado| estado.conexao == Conexao::ClienteAberto);
    assert!(aberto);
    handle.encerrar().unwrap();
}

struct LivePresente(mpsc::Sender<Instant>);

impl Fonte for LivePresente {
    fn snapshot(&mut self) -> Result<Option<Snapshot>, ErroRiot> {
        let _ = self.0.send(Instant::now());
        Ok(Some(serde_json::from_value(serde_json::json!({
            "gameData": {"gameTime": 123, "gameMode": "CLASSIC", "mapNumber": 11}
        }))?))
    }
}

struct LcuContador(mpsc::Sender<()>);

impl FonteLcu for LcuContador {
    fn leitura(&mut self) -> LeituraLcu {
        let _ = self.0.send(());
        LeituraLcu::default()
    }
}

#[test]
fn em_partida_polla_live_e_nao_consulta_lcu_nem_no_primeiro_ciclo() {
    let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let config = Config {
        pasta_vozes: pasta.path().join("vozes"),
        pasta_dados: pasta.path().join("dados"),
        ..Config::default()
    };
    let (live, vezes) = mpsc::channel();
    let (lcu, pedidos) = mpsc::channel();
    let handle = iniciar_com_fontes(
        config,
        pasta.path().join("config.toml"),
        LivePresente(live),
        LcuContador(lcu),
    );
    let antes = vezes.recv_timeout(Duration::from_secs(2)).unwrap();
    let depois = vezes.recv_timeout(Duration::from_secs(2)).unwrap();
    let intervalo = depois.duration_since(antes);
    assert!(
        (Duration::from_millis(380)..Duration::from_secs(1)).contains(&intervalo),
        "{intervalo:?}"
    );
    assert!(pedidos.try_recv().is_err());
    handle.encerrar().unwrap();
}
