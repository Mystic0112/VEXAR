//! Leitura local do fluxo de jogo e da seleção.
use crate::riot::{cliente_loopback, ler_resposta};
use reqwest::{
    StatusCode,
    blocking::{Client, Request},
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    env,
    fs::File,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const LIMITE_SESSAO: usize = 512 * 1024;
const LIMITE_INSTALACOES: usize = 1024 * 1024;
const LIMITE_LOCKFILE: usize = 4096;
const INTERVALO: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Fase {
    None,
    Lobby,
    Matchmaking,
    ReadyCheck,
    ChampSelect,
    GameStart,
    InProgress,
    Reconnect,
    WaitingForStats,
    PreEndOfGame,
    EndOfGame,
    #[serde(other)]
    Outra,
}

impl Fase {
    pub(crate) fn partida(self) -> bool {
        matches!(self, Self::GameStart | Self::InProgress | Self::Reconnect)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sessao {
    pub game_id: Option<u64>,
    pub local_player_cell_id: Option<u32>,
    pub actions: Vec<Vec<Acao>>,
    pub my_team: Vec<Membro>,
    pub their_team: Vec<Membro>,
    pub bans: Bans,
    pub timer: Timer,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Acao {
    pub id: Option<u32>,
    pub actor_cell_id: Option<u32>,
    pub champion_id: Option<u32>,
    pub completed: bool,
    pub is_in_progress: bool,
    #[serde(rename = "type")]
    pub tipo: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Membro {
    pub cell_id: Option<u32>,
    pub champion_id: Option<u32>,
    pub assigned_position: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bans {
    pub my_team_bans: Vec<i32>,
    pub their_team_bans: Vec<i32>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Timer {
    pub phase: String,
    pub adjusted_time_left_in_phase: Option<f64>,
    pub is_infinite: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LeituraLcu {
    pub aberto: bool,
    pub fase: Option<Fase>,
    pub sessao: Option<Sessao>,
}

pub trait FonteLcu: Send {
    fn leitura(&mut self) -> LeituraLcu;
}

pub(crate) struct ClienteLcu {
    cliente: Client,
    lockfile: PathBuf,
    instalacoes: Option<PathBuf>,
}

impl ClienteLcu {
    pub(crate) fn novo(lockfile: PathBuf) -> Option<Self> {
        let instalacoes = env::var_os("ProgramData")
            .map(PathBuf::from)
            .filter(|p| caminho_local(p))
            .map(|p| p.join("Riot Games").join("RiotClientInstalls.json"));
        Some(Self {
            cliente: cliente_loopback().ok()?,
            lockfile,
            instalacoes,
        })
    }

    fn get<T: DeserializeOwned>(&self, acesso: &Credencial<'_>, endpoint: Endpoint) -> Option<T> {
        let inicio = Instant::now();
        let resposta = self
            .cliente
            .execute(requisicao(&self.cliente, acesso, endpoint)?)
            .ok()?;
        if resposta.status() == StatusCode::NOT_FOUND {
            return None;
        }
        ler_resposta(resposta, inicio, LIMITE_SESSAO).ok()
    }

    fn lockfile(&self) -> Option<String> {
        let ler = |p: &Path| {
            if !caminho_local(p) {
                return None;
            }
            let bytes = ler_limitado(p, LIMITE_LOCKFILE).ok()?;
            let linha = String::from_utf8(bytes).ok()?;
            credencial(&linha)?;
            Some(linha)
        };
        ler(&self.lockfile).or_else(|| {
            caminhos_instalados(self.instalacoes.as_deref()?)
                .into_iter()
                .find_map(|p| ler(&p))
        })
    }
}

impl FonteLcu for ClienteLcu {
    fn leitura(&mut self) -> LeituraLcu {
        let linha = self.lockfile();
        let Some(acesso) = linha.as_deref().and_then(credencial) else {
            return LeituraLcu::default();
        };
        let fase = self.get(&acesso, Endpoint::Fluxo);
        let sessao = if fase == Some(Fase::ChampSelect) {
            self.get(&acesso, Endpoint::Selecao)
        } else {
            None
        };
        LeituraLcu {
            aberto: true,
            fase,
            sessao,
        }
    }
}

#[derive(Clone, Copy)]
enum Endpoint {
    Fluxo,
    Selecao,
}

impl Endpoint {
    fn caminho(self) -> &'static str {
        match self {
            Self::Fluxo => "/lol-gameflow/v1/gameflow-phase",
            Self::Selecao => "/lol-champ-select/v1/session",
        }
    }
}

struct Credencial<'a> {
    porta: u16,
    senha: &'a str,
}

fn credencial(linha: &str) -> Option<Credencial<'_>> {
    let mut campos = linha.trim_end_matches(['\r', '\n']).split(':');
    let nome = campos.next()?;
    let pid = campos.next()?.parse::<u32>().ok()?;
    let porta = campos.next()?.parse::<u16>().ok()?;
    let senha = campos.next()?;
    if !(nome.eq_ignore_ascii_case("LeagueClient") || nome.eq_ignore_ascii_case("LeagueClientUx"))
        || pid == 0
        || porta == 0
        || senha.is_empty()
        || !senha.bytes().all(|b| b.is_ascii_graphic())
        || campos.next() != Some("https")
        || campos.next().is_some()
    {
        return None;
    }
    Some(Credencial { porta, senha })
}

fn requisicao(cliente: &Client, acesso: &Credencial<'_>, endpoint: Endpoint) -> Option<Request> {
    cliente
        .get(format!(
            "https://127.0.0.1:{}{}",
            acesso.porta,
            endpoint.caminho()
        ))
        .basic_auth("riot", Some(acesso.senha))
        .build()
        .ok()
}

fn ler_limitado(caminho: &Path, limite: usize) -> io::Result<Vec<u8>> {
    let mut dados = Vec::new();
    File::open(caminho)?
        .take(limite as u64 + 1)
        .read_to_end(&mut dados)?;
    if dados.len() > limite {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(dados)
}

#[derive(Deserialize)]
struct Instalacoes {
    #[serde(default)]
    associated_client: BTreeMap<PathBuf, serde::de::IgnoredAny>,
}

fn caminhos_instalados(json: &Path) -> Vec<PathBuf> {
    ler_limitado(json, LIMITE_INSTALACOES)
        .ok()
        .and_then(|dados| serde_json::from_slice::<Instalacoes>(&dados).ok())
        .map_or_else(Vec::new, |dados| {
            dados
                .associated_client
                .into_keys()
                .filter(|p| caminho_local(p))
                .filter_map(|p| {
                    let executavel = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                        n.eq_ignore_ascii_case("LeagueClient.exe")
                            || n.eq_ignore_ascii_case("LeagueClientUx.exe")
                    });
                    if executavel {
                        p.parent().map(|dir| dir.join("lockfile"))
                    } else if p.join("LeagueClient.exe").is_file()
                        || p.join("LeagueClientUx.exe").is_file()
                    {
                        Some(p.join("lockfile"))
                    } else {
                        None
                    }
                })
                .collect()
        })
}

fn caminho_local(caminho: &Path) -> bool {
    if !caminho.is_absolute() || caminho.components().any(|p| p == Component::ParentDir) {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        matches!(caminho.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub(crate) struct Monitor {
    pedidos: Option<SyncSender<u64>>,
    respostas: Receiver<(u64, Instant, LeituraLcu)>,
    thread: Option<JoinHandle<()>>,
    pendente: bool,
    proxima: Instant,
}

impl Monitor {
    pub(crate) fn novo(mut fonte: Box<dyn FonteLcu>) -> io::Result<Self> {
        let (pedidos, entrada) = mpsc::sync_channel(1);
        let (saida, respostas) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("vexar-lcu".into())
            .spawn(move || {
                while let Ok(epoca) = entrada.recv() {
                    let leitura = fonte.leitura();
                    if saida.send((epoca, Instant::now(), leitura)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            pedidos: Some(pedidos),
            respostas,
            thread: Some(thread),
            pendente: false,
            proxima: Instant::now(),
        })
    }

    pub(crate) fn ciclo(&mut self, agora: Instant, fora: bool, epoca: u64) -> Option<LeituraLcu> {
        let resposta = self
            .respostas
            .try_recv()
            .ok()
            .and_then(|(origem, chegou, leitura)| {
                self.pendente = false;
                (fora && origem == epoca && agora.saturating_duration_since(chegou) < INTERVALO)
                    .then_some(leitura)
            });
        if fora && !self.pendente && agora >= self.proxima {
            self.pendente = self
                .pedidos
                .as_ref()
                .is_some_and(|pedidos| pedidos.try_send(epoca).is_ok());
            self.proxima = agora + INTERVALO;
        }
        resposta
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        drop(self.pedidos.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use reqwest::{Method, header::AUTHORIZATION};

    #[test]
    fn pedidos_lcu_sao_apenas_get_loopback_com_auth_sensivel() {
        let cliente = cliente_loopback().unwrap();
        let credencial = credencial("LeagueClient:123:49000:ficticio-de-teste:https\r\n").unwrap();
        for (endpoint, caminho) in [
            (Endpoint::Fluxo, "/lol-gameflow/v1/gameflow-phase"),
            (Endpoint::Selecao, "/lol-champ-select/v1/session"),
        ] {
            let pedido = requisicao(&cliente, &credencial, endpoint).unwrap();
            let url = pedido.url();
            assert_eq!(pedido.method(), Method::GET);
            assert_eq!(url.scheme(), "https");
            assert_eq!(url.host_str(), Some("127.0.0.1"));
            assert_eq!(url.port(), Some(49000));
            assert_eq!(url.path(), caminho);
            assert!(url.username().is_empty() && url.password().is_none() && url.query().is_none());
            let auth = &pedido.headers()[AUTHORIZATION];
            assert!(auth.is_sensitive());
            assert_eq!(auth, "Basic cmlvdDpmaWN0aWNpby1kZS10ZXN0ZQ==");
            assert!(!format!("{pedido:?}").contains("cmlvdD"));
        }
    }

    #[test]
    fn lockfile_rejeita_transporte_inseguro_e_credenciais_invalidas() {
        for linha in [
            "LeagueClient:123:49000:teste:http",
            "Outro:123:49000:teste:https",
            "LeagueClient:0:49000:teste:https",
            "LeagueClient:123:0:teste:https",
            "LeagueClient:123:49000::https",
            "LeagueClient:123:49000:seg redo:https",
            "LeagueClient:123:49000:um:dois:https",
            "LeagueClient:123:99999:teste:https",
        ] {
            assert!(credencial(linha).is_none());
        }
    }

    #[test]
    fn catalogo_local_filtra_paths_e_respeita_limite() {
        let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let dados = pasta.path().join("RiotClientInstalls.json");
        let executavel = pasta.path().join("LeagueClient.exe");
        let mut mapa = BTreeMap::new();
        for nome in [
            executavel,
            PathBuf::from("relative/LeagueClient.exe"),
            PathBuf::from(r"\\host\share\LeagueClient.exe"),
            pasta.path().join("../LeagueClient.exe"),
        ] {
            mapa.insert(nome, "valor não utilizado");
        }
        serde_json::to_writer(
            File::create(&dados).unwrap(),
            &serde_json::json!({"associated_client": mapa}),
        )
        .unwrap();
        assert_eq!(caminhos_instalados(&dados), [pasta.path().join("lockfile")]);
        std::fs::write(&dados, vec![b' '; LIMITE_INSTALACOES + 1]).unwrap();
        assert!(caminhos_instalados(&dados).is_empty());
    }
}
