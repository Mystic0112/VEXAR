use crate::{
    config::VOZES,
    dados::{Campeao, normalizar},
    eventos::{Detalhe, Fragmento, Selecao},
};
use rand::seq::IndexedRandom;
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::{self, Cursor, Read},
    path::Path,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};
use thiserror::Error;
use zip::{ZipArchive, result::ZipError};

const LIMITE_MP3: u64 = 8 * 1024 * 1024;
const LIMITE_MANIFEST: u64 = 4 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum ErroVoz {
    #[error("Falha ao ler o arquivo. Confira se existe e se pode ser aberto.")]
    Io(#[from] io::Error),
    #[error("Pacote de voz inválido. Confira o arquivo .pak.")]
    Zip(#[from] ZipError),
    #[error("JSON inválido. Confira o pacote de voz e os arquivos da pasta de dados.")]
    Json(#[from] serde_json::Error),
    #[error("Formato do manifesto não suportado ({0}). Confira o pacote de voz.")]
    Formato(u32),
    #[error("A chave {0} deve apontar para exatamente um arquivo. Confira o manifesto.")]
    Arquivos(String),
    #[error("Nome inválido no pacote de voz ({0}). Confira o arquivo .pak.")]
    Nome(String),
    #[error("A entrada {0} excede o limite de tamanho do pacote de voz.")]
    Limite(String),
    #[error("Fala indisponível ({0}). Confira os pacotes de voz instalados.")]
    Ausente(String),
    #[error(
        "Falha ao abrir a saída de áudio. Selecione uma saída ativa no Windows e tente de novo."
    )]
    Dispositivo(#[from] rodio::StreamError),
    #[error("A saída de áudio foi interrompida. Confira o dispositivo no Windows e tente de novo.")]
    Interrompido,
    #[error("Falha ao decodificar o MP3. Confira o pacote de voz.")]
    Decoder(#[from] rodio::decoder::DecoderError),
    #[error("Uma fala já está em reprodução.")]
    Ocupado,
    #[error("O player está indisponível. Reabra o VEXAR.")]
    Canal,
}

#[derive(Deserialize)]
struct Manifesto {
    format: u32,
    lines: BTreeMap<String, Linha>,
}

#[derive(Deserialize)]
struct Linha {
    files: Vec<String>,
}

type Arquivos = BTreeMap<String, String>;

pub struct Pacote {
    zip: ZipArchive<File>,
    arquivos: Arquivos,
}

impl Pacote {
    pub fn abrir(caminho: &Path) -> Result<Self, ErroVoz> {
        Self::abrir_com_referencia(caminho, None)
    }

    fn abrir_com_referencia(
        caminho: &Path,
        referencia: Option<&Arquivos>,
    ) -> Result<Self, ErroVoz> {
        let mut zip = ZipArchive::new(File::open(caminho)?)?;
        let nomes: HashSet<_> = zip.file_names().map(str::to_owned).collect();
        let arquivos = if let Some(referencia) = referencia {
            referencia
                .iter()
                .filter(|(_, nome)| nomes.contains(*nome))
                .map(|(chave, nome)| (chave.clone(), nome.clone()))
                .collect()
        } else {
            let dados = ler_entrada(&mut zip, "manifest.json", LIMITE_MANIFEST)?;
            let manifesto: Manifesto = serde_json::from_slice(&dados)?;
            if manifesto.format != 1 {
                return Err(ErroVoz::Formato(manifesto.format));
            }
            let mut arquivos = BTreeMap::new();
            for (chave, linha) in manifesto.lines {
                let [nome] = linha.files.as_slice() else {
                    return Err(ErroVoz::Arquivos(chave));
                };
                validar_nome(nome)?;
                if nomes.contains(nome) {
                    arquivos.insert(chave, nome.clone());
                }
            }
            arquivos
        };
        Ok(Self { zip, arquivos })
    }

    pub fn chaves(&self) -> impl Iterator<Item = &str> {
        self.arquivos.keys().map(String::as_str)
    }

    pub fn arquivo(&self, chave: &str) -> Option<&str> {
        self.arquivos.get(chave).map(String::as_str)
    }

    pub fn ler(&mut self, chave: &str) -> Result<Vec<u8>, ErroVoz> {
        let nome = self
            .arquivos
            .get(chave)
            .ok_or_else(|| ErroVoz::Ausente(chave.into()))?;
        ler_entrada(&mut self.zip, nome, LIMITE_MP3)
    }
}

fn validar_nome(nome: &str) -> Result<(), ErroVoz> {
    if nome.is_empty()
        || nome == "."
        || nome == ".."
        || !nome
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
    {
        return Err(ErroVoz::Nome(nome.into()));
    }
    Ok(())
}

fn ler_entrada(zip: &mut ZipArchive<File>, nome: &str, limite: u64) -> Result<Vec<u8>, ErroVoz> {
    validar_nome(nome)?;
    let entrada = zip.by_name(nome)?;
    if entrada.size() > limite {
        return Err(ErroVoz::Limite(nome.into()));
    }
    let mut dados = Vec::new();
    entrada.take(limite + 1).read_to_end(&mut dados)?;
    if dados.len() as u64 > limite {
        return Err(ErroVoz::Limite(nome.into()));
    }
    Ok(dados)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clipe {
    pub voz: String,
    pub chave: String,
    pub arquivo: String,
}

pub struct Vozes {
    pacotes: HashMap<String, Pacote>,
    padrao: Arquivos,
    indice_campeoes: HashMap<(&'static str, String), Vec<String>>,
    ultimas: HashMap<String, String>,
    pub erros: Vec<(String, ErroVoz)>,
}

impl Vozes {
    pub fn abrir(pasta: &Path) -> Self {
        let mut vozes = Self {
            pacotes: HashMap::new(),
            padrao: BTreeMap::new(),
            indice_campeoes: HashMap::new(),
            ultimas: HashMap::new(),
            erros: Vec::new(),
        };
        for id in VOZES {
            let caminho = pasta.join(format!("{id}.pak"));
            let referencia = (id == "fun").then_some(&vozes.padrao);
            match Pacote::abrir_com_referencia(&caminho, referencia) {
                Ok(pacote) => {
                    if id == "padrao" {
                        vozes.padrao.clone_from(&pacote.arquivos);
                    }
                    vozes.pacotes.insert(id.into(), pacote);
                }
                Err(erro) => vozes.erros.push((id.into(), erro)),
            }
        }
        for chave in vozes.pacotes.values().flat_map(Pacote::chaves) {
            if let Some((grupo, nome)) = chave_campeao(chave) {
                vozes
                    .indice_campeoes
                    .entry((grupo, normalizar(nome)))
                    .or_default()
                    .push(chave.into());
            }
        }
        for chaves in vozes.indice_campeoes.values_mut() {
            chaves.sort_unstable();
            chaves.dedup();
        }
        vozes
    }

    pub fn disponiveis(&self) -> Vec<String> {
        VOZES
            .into_iter()
            .filter(|id| {
                self.pacotes
                    .get(*id)
                    .is_some_and(|p| !p.arquivos.is_empty())
            })
            .map(str::to_owned)
            .collect()
    }

    pub fn candidatos(&self, selecao: &Selecao, campeoes: &[Campeao]) -> Vec<String> {
        match selecao {
            Selecao::Grupo(grupo) => ["padrao", "roberta"]
                .into_iter()
                .filter_map(|voz| self.pacotes.get(voz))
                .find_map(|pacote| {
                    let chaves: Vec<_> = pacote
                        .chaves()
                        .filter(|chave| {
                            *chave == grupo
                                || chave
                                    .strip_prefix(grupo.as_str())
                                    .and_then(|s| s.strip_prefix('.'))
                                    .is_some_and(|s| s.parse::<u32>().is_ok())
                        })
                        .map(str::to_owned)
                        .collect();
                    (!chaves.is_empty()).then_some(chaves)
                })
                .unwrap_or_default(),
            Selecao::Variantes { grupo, numeros } => numeros
                .iter()
                .map(|numero| format!("{grupo}.{numero}"))
                .filter(|chave| self.clipe("padrao", chave).is_some())
                .collect(),
            Selecao::Campeao { grupo, nome } => {
                let nome = normalizar(nome);
                let aliases = campeoes.iter().find(|c| c.corresponde(&nome));
                let mut chaves: Vec<_> = std::iter::once(nome)
                    .chain(aliases.into_iter().flat_map(Campeao::nomes).map(normalizar))
                    .filter_map(|alias| self.indice_campeoes.get(&(*grupo, alias)))
                    .flatten()
                    .cloned()
                    .collect();
                chaves.sort_unstable();
                chaves.dedup();
                chaves
            }
        }
    }

    pub fn resolver(
        &mut self,
        voz: &str,
        selecao: &Selecao,
        campeoes: &[Campeao],
    ) -> Option<Clipe> {
        let chaves = self.candidatos(selecao, campeoes);
        let grupo = match selecao {
            Selecao::Grupo(grupo) | Selecao::Variantes { grupo, .. } => grupo.clone(),
            Selecao::Campeao { grupo, nome } => {
                let nome = normalizar(nome);
                let slug = campeoes
                    .iter()
                    .find(|c| c.corresponde(&nome))
                    .map_or(nome, |c| normalizar(&c.canonical));
                format!("{grupo}.{slug}")
            }
        };
        // Sorteia entre todas as chaves elegíveis e aplica fallback por chave.
        let ultima = self.ultimas.get(&grupo);
        let opcoes: Vec<_> = chaves
            .iter()
            .filter(|chave| Some(*chave) != ultima || chaves.len() == 1)
            .filter_map(|chave| self.clipe(voz, chave))
            .collect();
        let escolha = opcoes.choose(&mut rand::rng())?.clone();
        self.ultimas.insert(grupo, escolha.chave.clone());
        Some(escolha)
    }

    pub fn clipe(&self, voz: &str, chave: &str) -> Option<Clipe> {
        [voz, "padrao", "roberta"].into_iter().find_map(|id| {
            let arquivo = self.pacotes.get(id)?.arquivo(chave)?;
            Some(Clipe {
                voz: id.into(),
                chave: chave.into(),
                arquivo: arquivo.into(),
            })
        })
    }

    pub fn ler(&mut self, clipe: &Clipe) -> Result<Vec<u8>, ErroVoz> {
        self.pacotes
            .get_mut(&clipe.voz)
            .ok_or_else(|| ErroVoz::Ausente(clipe.chave.clone()))?
            .ler(&clipe.chave)
    }

    pub fn sequencia(
        &mut self,
        principal: Clipe,
        detalhe: &Detalhe,
        campeoes: &[Campeao],
    ) -> Result<Vec<Clipe>, ErroVoz> {
        let obrigatorio = |vozes: &Self, chave: &str| {
            vozes
                .clipe(&principal.voz, chave)
                .ok_or_else(|| ErroVoz::Ausente(chave.into()))
        };
        if let Detalhe::Composto { antes, depois } = detalhe {
            let mut resolver = |f: &Fragmento| match f {
                Fragmento::Numero(n) => obrigatorio(self, &format!("number.{n}")),
                Fragmento::Chave(chave) => obrigatorio(self, chave),
                Fragmento::Item(slug) => obrigatorio(self, &format!("item.{slug}")),
                Fragmento::Campeao(nome) | Fragmento::DicaInimigo(nome) => self
                    .resolver(
                        &principal.voz,
                        &Selecao::Campeao {
                            grupo: if matches!(f, Fragmento::Campeao(_)) {
                                "champion"
                            } else {
                                "enemy_tip"
                            },
                            nome: nome.clone(),
                        },
                        campeoes,
                    )
                    .ok_or_else(|| ErroVoz::Ausente(format!("champion.{nome}"))),
            };
            let prefixo = antes
                .iter()
                .map(&mut resolver)
                .collect::<Result<Vec<_>, _>>()?;
            let sufixo = depois.iter().map(resolver).collect::<Result<Vec<_>, _>>()?;
            return Ok(prefixo
                .into_iter()
                .chain([principal])
                .chain(sufixo)
                .collect());
        }
        let partes = match detalhe {
            Detalhe::Nivel6Inimigo(nome) => {
                let sufixo = match principal.chave.as_str() {
                    "tips.enemy_level6.1" => "tips.enemy_level6.4",
                    "tips.enemy_level6.2" => "tips.enemy_level6.5",
                    "tips.enemy_level6.3" => "tips.enemy_level6.6",
                    _ => return Err(ErroVoz::Ausente(principal.chave)),
                };
                Some((nome, vec![obrigatorio(self, sufixo)?]))
            }
            Detalhe::PicoInimigo { campeao, minutos } => Some((
                campeao,
                vec![
                    obrigatorio(self, "mental.enemy_spike.2")?,
                    obrigatorio(self, &format!("number.{minutos}"))?,
                    obrigatorio(self, "mental.enemy_spike.3")?,
                ],
            )),
            _ => None,
        };
        if let Some((nome, depois)) = partes {
            let selecao = Selecao::Campeao {
                grupo: "champion",
                nome: nome.clone(),
            };
            let nome = self
                .resolver(&principal.voz, &selecao, campeoes)
                .ok_or_else(|| ErroVoz::Ausente(format!("champion.{nome}")))?;
            return Ok([principal, nome].into_iter().chain(depois).collect());
        }
        if let Detalhe::Farm(numero) | Detalhe::Nivel(numero) = detalhe {
            return Ok(vec![
                obrigatorio(self, &format!("number.{numero}"))?,
                principal,
            ]);
        }
        let chave = match detalhe {
            Detalhe::Item { .. } => principal
                .chave
                .strip_prefix("build.item_power.")
                .map(|slug| format!("item.{slug}")),
            _ => None,
        };
        Ok(chave
            .and_then(|chave| self.clipe(&principal.voz, &chave))
            .into_iter()
            .chain(std::iter::once(principal))
            .collect())
    }
}

fn chave_campeao(chave: &str) -> Option<(&'static str, &str)> {
    let partes: Vec<_> = chave.split('.').collect();
    match partes.as_slice() {
        ["champion", nome] => Some(("champion", nome)),
        ["champion_tip", nome, n] if n.parse::<u32>().is_ok() => Some(("champion_tip", nome)),
        ["enemy_tip", nome, n] if n.parse::<u32>().is_ok() => Some(("enemy_tip", nome)),
        ["mental", "respawn", n, nome] if n.parse::<u32>().is_ok() => {
            Some(("mental.respawn", nome))
        }
        _ => None,
    }
}

#[derive(Default, Deserialize)]
pub struct Textos {
    #[serde(flatten)]
    linhas: HashMap<String, String>,
}

impl Textos {
    pub fn carregar(pasta: &Path) -> Result<Self, ErroVoz> {
        Ok(serde_json::from_reader(io::BufReader::new(File::open(
            pasta.join("textos.json"),
        )?))?)
    }

    pub fn texto_sequencia(&self, clipes: &[Clipe], detalhe: &Detalhe, campeao: &str) -> String {
        match detalhe {
            Detalhe::Composto { antes, depois } => {
                let mut partes = antes
                    .iter()
                    .map(Some)
                    .chain([None])
                    .chain(depois.iter().map(Some));
                clipes
                    .iter()
                    .zip(&mut partes)
                    .map(|(clipe, parte)| match parte {
                        Some(Fragmento::Numero(n)) => n.to_string(),
                        Some(Fragmento::Campeao(nome)) => nome.clone(),
                        Some(Fragmento::Item(slug)) => self
                            .linhas
                            .get(&clipe.chave)
                            .cloned()
                            .unwrap_or_else(|| slug.replace('_', " ")),
                        _ => self.texto(&clipe.chave, &Detalhe::Nenhum, campeao),
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            Detalhe::Nivel6Inimigo(nome) | Detalhe::PicoInimigo { campeao: nome, .. } => clipes
                .iter()
                .map(|clipe| {
                    if clipe.chave.starts_with("champion.") {
                        nome.clone()
                    } else if let Some(n) = clipe.chave.strip_prefix("number.") {
                        n.into()
                    } else {
                        self.texto(&clipe.chave, &Detalhe::Nenhum, campeao)
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
            _ => clipes.last().map_or_else(String::new, |clipe| {
                self.texto(&clipe.chave, detalhe, campeao)
            }),
        }
    }

    pub fn texto(&self, chave: &str, detalhe: &Detalhe, campeao: &str) -> String {
        let texto = self
            .linhas
            .get(chave)
            .cloned()
            .or_else(|| {
                let (grupo, _) = chave.rsplit_once('.')?;
                self.linhas
                    .get(grupo)
                    .map(|texto| texto.replace("{champion}", campeao))
            })
            .unwrap_or_else(|| {
                if chave == "kill.penta_kill" {
                    "Pentakill!".into()
                } else {
                    chave.into()
                }
            });
        match detalhe {
            Detalhe::Farm(n) | Detalhe::Nivel(n) => format!("{n} {texto}"),
            Detalhe::Item { nome, .. } if !nome.is_empty() => format!("{nome} — {texto}"),
            _ => texto,
        }
    }
}

pub fn carregar_campeoes(pasta: &Path) -> Result<Vec<Campeao>, ErroVoz> {
    Ok(serde_json::from_reader(io::BufReader::new(File::open(
        pasta.join("champions.json"),
    )?))?)
}

#[derive(Debug)]
pub enum RetornoAudio {
    Iniciou,
    Terminou,
    Interrompeu,
    Erro(ErroVoz),
}

enum ComandoAudio {
    Tocar(Vec<Vec<u8>>),
    Volume(u8),
    Parar,
    Interromper,
    Encerrar,
}

pub struct Player {
    comandos: Sender<ComandoAudio>,
    retornos: Receiver<RetornoAudio>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    pub fn novo(volume: u8) -> Result<Self, ErroVoz> {
        let (comandos, entrada) = mpsc::channel();
        let (saida, retornos) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("vexar-audio".into())
            .spawn(move || reproduzir(entrada, saida, volume, preparar))?;
        Ok(Self {
            comandos,
            retornos,
            thread: Some(thread),
        })
    }

    pub fn tocar(&self, audios: Vec<Vec<u8>>) -> Result<(), ErroVoz> {
        self.enviar(ComandoAudio::Tocar(audios))
    }

    pub fn volume(&self, volume: u8) -> Result<(), ErroVoz> {
        self.enviar(ComandoAudio::Volume(volume))
    }

    pub fn parar(&self) -> Result<(), ErroVoz> {
        self.enviar(ComandoAudio::Parar)
    }
    pub(crate) fn interromper(&self) -> Result<(), ErroVoz> {
        self.enviar(ComandoAudio::Interromper)
    }

    pub fn retornos(&self) -> &Receiver<RetornoAudio> {
        &self.retornos
    }

    fn enviar(&self, comando: ComandoAudio) -> Result<(), ErroVoz> {
        self.comandos.send(comando).map_err(|_| ErroVoz::Canal)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.enviar(ComandoAudio::Encerrar);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn reproduzir<S>(
    entrada: Receiver<ComandoAudio>,
    saida: Sender<RetornoAudio>,
    mut volume: u8,
    preparar: impl Fn(Vec<Vec<u8>>, u8) -> Result<Reproducao<S>, ErroVoz>,
) {
    let mut ativo: Option<Reproducao<S>> = None;
    loop {
        let comando = if ativo.is_some() {
            entrada.recv_timeout(Duration::from_millis(20))
        } else {
            entrada.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match comando {
            Ok(ComandoAudio::Tocar(audios)) => {
                let retorno = if ativo.is_some() {
                    RetornoAudio::Erro(ErroVoz::Ocupado)
                } else {
                    match preparar(audios, volume) {
                        Ok(novo) => {
                            ativo = Some(novo);
                            RetornoAudio::Iniciou
                        }
                        Err(erro) => RetornoAudio::Erro(erro),
                    }
                };
                if saida.send(retorno).is_err() {
                    break;
                }
            }
            Ok(ComandoAudio::Volume(valor)) => {
                volume = valor;
                if let Some(ativo) = &ativo {
                    ativo.sink.set_volume(f32::from(volume.min(100)) / 100.0);
                }
            }
            Ok(comando @ (ComandoAudio::Parar | ComandoAudio::Interromper)) => {
                if let Some(reproducao) = ativo.take() {
                    reproducao.sink.stop();
                    drop(reproducao);
                    let retorno = if matches!(comando, ComandoAudio::Interromper) {
                        RetornoAudio::Interrompeu
                    } else {
                        RetornoAudio::Terminou
                    };
                    if saida.send(retorno).is_err() {
                        break;
                    }
                }
            }
            Ok(ComandoAudio::Encerrar) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let retorno = ativo.as_ref().and_then(Reproducao::fim);
        if let Some(retorno) = retorno {
            ativo = None;
            if saida.send(retorno).is_err() {
                break;
            }
        }
    }
}

struct Reproducao<S> {
    sink: Sink,
    _stream: S,
    falhas: Receiver<()>,
}

impl<S> Reproducao<S> {
    fn fim(&self) -> Option<RetornoAudio> {
        if self.falhas.try_recv().is_ok() {
            Some(RetornoAudio::Erro(ErroVoz::Interrompido))
        } else {
            self.sink.empty().then_some(RetornoAudio::Terminou)
        }
    }
}

fn preparar(audios: Vec<Vec<u8>>, volume: u8) -> Result<Reproducao<OutputStream>, ErroVoz> {
    let audios = audios
        .into_iter()
        .map(|dados| Decoder::try_from(Cursor::new(dados)))
        .collect::<Result<Vec<_>, _>>()?;
    let (erro, falhas) = mpsc::sync_channel(1);
    // Cada fala abre a saída atual do sistema. Ao terminar ou falhar, o stream é descartado.
    let mut stream = OutputStreamBuilder::from_default_device()?
        .with_error_callback(move |_| {
            let _ = erro.try_send(());
        })
        .open_stream_or_fallback()?;
    stream.log_on_drop(false);
    let sink = Sink::connect_new(stream.mixer());
    sink.set_volume(f32::from(volume.min(100)) / 100.0);
    sink.pause();
    for audio in audios {
        sink.append(audio);
    }
    sink.play();
    Ok(Reproducao {
        sink,
        _stream: stream,
        falhas,
    })
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn falha_de_saida_notifica_e_proxima_fala_abre_nova_saida() {
        let (comandos, entrada) = mpsc::channel();
        let (saida, retornos) = mpsc::channel();
        let worker = thread::spawn(move || {
            let aberturas = Cell::new(0);
            reproduzir(entrada, saida, 50, |_, _| {
                aberturas.set(aberturas.get() + 1);
                let (mixer, fonte) = rodio::mixer::mixer(1, 44_100);
                let sink = Sink::connect_new(&mixer);
                let (erro, falhas) = mpsc::channel();
                if aberturas.get() == 1 {
                    erro.send(()).unwrap();
                }
                Ok(Reproducao {
                    sink,
                    _stream: fonte,
                    falhas,
                })
            });
            aberturas.get()
        });
        let receber = || retornos.recv_timeout(Duration::from_secs(2)).unwrap();
        comandos.send(ComandoAudio::Tocar(Vec::new())).unwrap();
        assert!(matches!(receber(), RetornoAudio::Iniciou));
        assert!(matches!(
            receber(),
            RetornoAudio::Erro(ErroVoz::Interrompido)
        ));
        comandos.send(ComandoAudio::Tocar(Vec::new())).unwrap();
        assert!(matches!(receber(), RetornoAudio::Iniciou));
        assert!(matches!(receber(), RetornoAudio::Terminou));
        comandos.send(ComandoAudio::Encerrar).unwrap();
        assert_eq!(worker.join().unwrap(), 2);
    }
}
