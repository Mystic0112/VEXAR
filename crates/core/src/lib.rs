#![forbid(unsafe_code)]

pub mod coach;
pub mod config;
pub mod dados;
pub mod eventos;
pub mod lcu;
pub mod metadados;
pub mod riot;
mod selecao;
pub mod servico;
pub mod voz;

pub use servico::{Comando, Conexao, Estado, Fala, ServicoHandle, iniciar};
