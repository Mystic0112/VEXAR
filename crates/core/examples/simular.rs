#[path = "simular/partida.rs"]
mod partida;

use std::{
    collections::BTreeMap, env, fs::File, io::BufReader, path::PathBuf, process::ExitCode,
    time::Duration,
};
use thiserror::Error;
use vexar_core::{
    config::{Config, VOZES},
    eventos::{Motor, Selecao},
    metadados::Metadados,
    riot::Snapshot,
    servico::formatar_tempo,
    voz::{ErroVoz, Player, RetornoAudio, Vozes, carregar_campeoes},
};

const AJUDA: &str = "Usage: simular [timeline.json] [--voices PATH] [--data PATH] [--voice NAME] [--tocar] [--rotas]";

#[derive(Debug, Error)]
enum Erro {
    #[error("{AJUDA}")]
    Argumentos,
    #[error("Timeline I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("Timeline JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Voice operation failed: {0}")]
    Voz(#[from] ErroVoz),
    #[error("No usable voice packages in {0}")]
    SemPacotes(PathBuf),
    #[error("Audio completion timed out")]
    Audio,
    #[error(transparent)]
    Simulado(#[from] partida::ErroSimulado),
}

fn executar() -> Result<(), Erro> {
    let mut config = Config::default();
    let mut timeline = None;
    let mut rotas = false;
    let mut tocar = false;
    let mut usar_pacotes = false;
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--help" | "-h") => {
                println!("{AJUDA}");
                return Ok(());
            }
            Some("--tocar") => tocar = true,
            Some("--rotas") => rotas = true,
            Some("--voices") => {
                config.pasta_vozes = args.next().ok_or(Erro::Argumentos)?.into();
                usar_pacotes = true;
            }
            Some("--data") => config.pasta_dados = args.next().ok_or(Erro::Argumentos)?.into(),
            Some("--voice") => {
                config.voz = args
                    .next()
                    .and_then(|arg| arg.into_string().ok())
                    .filter(|voz| VOZES.contains(&voz.as_str()))
                    .ok_or(Erro::Argumentos)?;
                usar_pacotes = true;
            }
            Some(arg) if arg.starts_with('-') => return Err(Erro::Argumentos),
            _ if timeline.is_none() => timeline = Some(PathBuf::from(arg)),
            _ => return Err(Erro::Argumentos),
        }
    }
    if rotas {
        if tocar || timeline.is_some() {
            return Err(Erro::Argumentos);
        }
        let mut vozes = Vozes::abrir(&config.pasta_vozes);
        let local = config.pasta_vozes.join("padrao.pak").is_file();
        let campeoes = carregar_campeoes(&config.pasta_dados).unwrap_or_default();
        if !local {
            eprintln!("Pacote padrão ausente; validação dos clipes pulada.");
        }
        for (rota, categorias) in partida::rotas(&config, local.then_some(&mut vozes), &campeoes)? {
            let falas = categorias.values().sum::<usize>();
            let contagens = categorias
                .iter()
                .map(|(c, n)| format!("{c}={n}"))
                .collect::<Vec<_>>()
                .join(" ");
            println!(
                "{rota}\t{falas}\t{:.2} falas/min\t{contagens}",
                falas as f64 / 30.0
            );
        }
        return Ok(());
    }
    let usar_pacotes = usar_pacotes || tocar || timeline.is_some();
    let snapshots: Vec<Snapshot> = match timeline {
        Some(caminho) => serde_json::from_reader(BufReader::new(File::open(caminho)?))?,
        None => serde_json::from_str(include_str!("../tests/fixtures/coaching.json"))?,
    };
    let mut vozes = usar_pacotes.then(|| Vozes::abrir(&config.pasta_vozes));
    if vozes
        .as_ref()
        .is_some_and(|vozes| vozes.disponiveis().is_empty())
    {
        return Err(Erro::SemPacotes(config.pasta_vozes));
    }
    let campeoes = usar_pacotes
        .then(|| carregar_campeoes(&config.pasta_dados))
        .transpose()?
        .unwrap_or_default();
    let player = tocar.then(|| Player::novo(config.volume)).transpose()?;
    if !usar_pacotes {
        eprintln!("Sample timeline. Filenames are illustrative.");
    }
    let mut motor = Motor::com_metadados(
        Metadados::carregar(&config.pasta_dados, &campeoes).unwrap_or_else(|erro| {
            eprintln!("{erro}");
            Metadados::default()
        }),
    );
    let mut anterior = None;
    let mut categorias = BTreeMap::<&str, usize>::new();
    for atual in &snapshots {
        for evento in motor.avaliar(anterior, atual, &config) {
            let Some(selecao) = &evento.selecao else {
                continue;
            };
            *categorias.entry(evento.categoria).or_default() += 1;
            let tempo = formatar_tempo(evento.tempo);
            if let Some(vozes) = &mut vozes {
                let clipe = vozes
                    .resolver(&config.voz, selecao, &campeoes)
                    .ok_or_else(|| ErroVoz::Ausente(format!("{selecao:?}")))?;
                let clipes = vozes.sequencia(clipe, &evento.detalhe, &campeoes)?;
                let arquivos = clipes
                    .iter()
                    .map(|clipe| clipe.arquivo.as_str())
                    .collect::<Vec<_>>()
                    .join(" + ");
                println!("{tempo}\t{}\t{arquivos}", evento.chave().unwrap_or(""));
                if let Some(player) = &player {
                    let audios = clipes
                        .iter()
                        .map(|clipe| vozes.ler(clipe))
                        .collect::<Result<Vec<_>, _>>()?;
                    player.tocar(audios)?;
                    loop {
                        match player
                            .retornos()
                            .recv_timeout(Duration::from_secs(60))
                            .map_err(|_| Erro::Audio)?
                        {
                            RetornoAudio::Terminou | RetornoAudio::Interrompeu => break,
                            RetornoAudio::Erro(erro) => return Err(erro.into()),
                            RetornoAudio::Iniciou => {}
                        }
                    }
                }
            } else {
                let chave = chave_ilustrativa(selecao);
                println!("{tempo}\t{chave}\tsimulado_{chave}.mp3");
            }
        }
        anterior = Some(atual);
    }
    for (categoria, total) in categorias {
        println!("{categoria}\t{total}");
    }
    Ok(())
}

fn chave_ilustrativa(selecao: &Selecao) -> String {
    match selecao {
        Selecao::Grupo(chave) => chave.clone(),
        Selecao::Variantes { grupo, numeros } => numeros
            .first()
            .map_or_else(|| grupo.clone(), |n| format!("{grupo}.{n}")),
        Selecao::Campeao { grupo, nome } => {
            format!("{grupo}.{}", vexar_core::dados::normalizar(nome))
        }
    }
}

fn main() -> ExitCode {
    match executar() {
        Ok(()) => ExitCode::SUCCESS,
        Err(erro) => {
            eprintln!("Error: {erro}");
            ExitCode::FAILURE
        }
    }
}
