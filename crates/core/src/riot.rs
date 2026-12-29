pub use crate::dados::Snapshot;
use reqwest::{
    StatusCode,
    blocking::{Client, Response},
    redirect::Policy,
};
use serde::de::DeserializeOwned;
use std::{
    io::{self, Read},
    time::{Duration, Instant},
};
use thiserror::Error;

const ENDERECO: &str = "https://127.0.0.1:2999/liveclientdata/allgamedata";
const PRAZO: Duration = Duration::from_millis(800);
const LIMITE: usize = 8 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum ErroRiot {
    #[error("Falha ao acessar o Live Client. Confira se o jogo está aberto.")]
    Http(#[from] reqwest::Error),
    #[error("O Live Client respondeu com HTTP {}. Confira se a partida carregou.", .0.as_u16())]
    Status(StatusCode),
    #[error("Falha ao ler o Live Client. Confira se a partida continua aberta.")]
    Corpo(#[from] io::Error),
    #[error("A resposta do Live Client excedeu o limite de tamanho.")]
    Limite,
    #[error("O Live Client ainda está sem dados. Confira se a partida já carregou.")]
    Prazo,
    #[error("O Live Client enviou dados inválidos. Confira a versão do jogo.")]
    Json(#[from] serde_json::Error),
}

impl ErroRiot {
    pub(crate) fn sem_dados_temporario(&self) -> bool {
        match self {
            Self::Prazo | Self::Status(StatusCode::NOT_FOUND) => true,
            Self::Http(erro) => erro.is_timeout(),
            Self::Corpo(erro) => {
                matches!(
                    erro.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) || erro
                    .get_ref()
                    .and_then(|e| e.downcast_ref::<reqwest::Error>())
                    .is_some_and(reqwest::Error::is_timeout)
            }
            _ => false,
        }
    }
}

pub trait Fonte: Send {
    /// None means the Live Client is unavailable (expected outside a match).
    fn snapshot(&mut self) -> Result<Option<Snapshot>, ErroRiot>;
}

pub struct ClienteLive {
    cliente: Client,
}

impl ClienteLive {
    pub fn novo() -> Result<Self, ErroRiot> {
        Ok(Self {
            cliente: cliente_loopback()?,
        })
    }
}

impl Fonte for ClienteLive {
    fn snapshot(&mut self) -> Result<Option<Snapshot>, ErroRiot> {
        let inicio = Instant::now();
        let resposta = match self.cliente.get(ENDERECO).send() {
            Ok(resposta) => resposta,
            Err(erro) if erro.is_connect() => return Ok(None),
            Err(erro) => return Err(erro.into()),
        };
        ler_resposta(resposta, inicio, LIMITE).map(Some)
    }
}

pub(crate) fn cliente_loopback() -> Result<Client, reqwest::Error> {
    // Os adaptadores só constroem URLs fixas em 127.0.0.1.
    Client::builder()
        .use_rustls_tls()
        .https_only(true)
        .no_proxy()
        .redirect(Policy::none())
        .danger_accept_invalid_certs(true)
        .connect_timeout(Duration::from_millis(300))
        .timeout(PRAZO)
        .build()
}

pub(crate) fn ler_resposta<T: DeserializeOwned>(
    mut resposta: Response,
    inicio: Instant,
    limite: usize,
) -> Result<T, ErroRiot> {
    if !resposta.status().is_success() {
        return Err(ErroRiot::Status(resposta.status()));
    }
    if resposta.content_length().is_some_and(|n| n > limite as u64) {
        return Err(ErroRiot::Limite);
    }
    let mut dados = Vec::new();
    let mut bloco = [0; 8192];
    loop {
        if inicio.elapsed() >= PRAZO {
            return Err(ErroRiot::Prazo);
        }
        let n = resposta.read(&mut bloco)?;
        if inicio.elapsed() >= PRAZO {
            return Err(ErroRiot::Prazo);
        }
        if n == 0 {
            break;
        }
        if dados.len() + n > limite {
            return Err(ErroRiot::Limite);
        }
        dados.extend_from_slice(&bloco[..n]);
    }
    Ok(serde_json::from_slice(&dados)?)
}
