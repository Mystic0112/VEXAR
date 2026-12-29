use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const LIMITE: u64 = 64 * 1024;
const NOME: &str = "vexar.log";

#[derive(Clone)]
pub struct Log(Option<PathBuf>);

// Apenas mensagens fixas do aplicativo. Nenhuma resposta do jogo ou da LCU chega ao log.
#[derive(Clone, Copy)]
pub enum EventoLog {
    Inicio,
    Saida,
    FalhaInicio,
    ConfigInvalida,
    FalhaBandeja,
    FalhaAutostart,
    FalhaServico,
}

impl EventoLog {
    fn texto(self) -> &'static str {
        match self {
            Self::Inicio => "VEXAR iniciado",
            Self::Saida => "VEXAR encerrado",
            Self::FalhaInicio => "Falha ao iniciar o aplicativo",
            Self::ConfigInvalida => "Configuração indisponível; padrões carregados",
            Self::FalhaBandeja => "Bandeja indisponível",
            Self::FalhaAutostart => "Falha ao acessar a inicialização automática",
            Self::FalhaServico => "Serviço indisponível",
        }
    }
}

impl Log {
    pub fn novo(pasta: Option<PathBuf>) -> Self {
        Self(pasta)
    }

    pub fn registrar(&self, evento: EventoLog) {
        if let Some(pasta) = &self.0 {
            let _ = self.escrever(pasta, evento);
        }
    }

    fn escrever(&self, pasta: &std::path::Path, evento: EventoLog) -> io::Result<()> {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let linha = format!("{unix} {}\n", evento.texto());
        fs::create_dir_all(pasta)?;
        let caminho = pasta.join(NOME);
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&caminho)?;
        if log.metadata()?.len().saturating_add(linha.len() as u64) > LIMITE {
            drop(log);
            log = OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&caminho)?;
        }
        log.write_all(linha.as_bytes())
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn reinicia_log_quando_ultrapassaria_o_limite() {
        let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let caminho = pasta.path().join(NOME);
        let arquivo = fs::File::create(&caminho).unwrap();
        arquivo.set_len(LIMITE).unwrap();
        drop(arquivo);
        let log = Log::novo(Some(pasta.path().into()));
        log.registrar(EventoLog::Inicio);
        let conteudo = fs::read_to_string(caminho).unwrap();
        assert!(conteudo.ends_with("VEXAR iniciado\n"));
        assert!(conteudo.len() < 128);
    }
}
