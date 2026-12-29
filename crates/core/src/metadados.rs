use crate::dados::{Campeao, Jogador, normalizar};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufReader},
    path::Path,
};
use thiserror::Error;

#[derive(Clone, Copy, Default, Deserialize)]
pub(crate) struct Entrada {
    pub first_gank_secs: Option<u32>,
    pub scaling_level: Option<u32>,
    #[serde(skip)]
    tags: u8,
}

#[derive(Default)]
pub struct Metadados(BTreeMap<String, EntradaCompleta>, BTreeMap<u32, ItemLocal>);

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct EntradaCompleta {
    #[serde(flatten)]
    pub base: Entrada,
    pub damage: String,
    pub lanes: Vec<String>,
    pub counters: Vec<String>,
    // A ausência das tags não é evidência de composição sem controle de grupo.
    pub tags: Option<Vec<String>>,
}

impl EntradaCompleta {
    pub fn tag(&self, tag: &str) -> bool {
        self.tags
            .as_ref()
            .is_some_and(|tags| tags.iter().any(|t| t.eq_ignore_ascii_case(tag)))
    }
}

#[derive(Deserialize)]
pub(crate) struct ItemLocal {
    pub chave_voz: Option<String>,
    pub custo: Option<u32>,
    pub bota: Option<bool>,
}

const TAGS: [&str; 4] = [
    "ASSASSIN",
    "VISION_ASSASSIN_JUNGLER",
    "STEALTH_JUNGLER",
    "HEALER",
];

impl Entrada {
    pub(crate) fn tem_tag(&self, tag: &str) -> bool {
        TAGS.iter()
            .position(|t| *t == tag)
            .is_some_and(|i| self.tags & (1 << i) != 0)
    }
}

#[derive(Debug, Error)]
pub enum ErroMetadados {
    #[error("Falha ao abrir champion-metadata.json. Confira as permissões.")]
    Io(#[from] io::Error),
    #[error("champion-metadata.json inválido. Confira o formato e os valores numéricos.")]
    Json(#[from] serde_json::Error),
    #[error("champion-metadata.json contém um campeão sem nome, valores inválidos ou duplicados.")]
    Campo,
    #[error("itens.json inválido. Confira o catálogo local de itens.")]
    Itens,
}

impl Metadados {
    pub fn carregar(pasta: &Path, campeoes: &[Campeao]) -> Result<Self, ErroMetadados> {
        let itens = match File::open(pasta.join("itens.json")) {
            Ok(f) => {
                serde_json::from_reader(BufReader::new(f)).map_err(|_| ErroMetadados::Itens)?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(_) => return Err(ErroMetadados::Itens),
        };
        let entradas: BTreeMap<String, EntradaCompleta> =
            match File::open(pasta.join("champion-metadata.json")) {
                Ok(f) => serde_json::from_reader(BufReader::new(f))?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
                Err(e) => return Err(e.into()),
            };
        let mut dados = BTreeMap::new();
        for (nome, mut entrada) in entradas {
            entrada.base.tags = TAGS
                .iter()
                .enumerate()
                .fold(0, |bits, (i, tag)| bits | (u8::from(entrada.tag(tag)) << i));
            let chave = normalizar(&nome);
            if chave.is_empty()
                || entrada.base.first_gank_secs == Some(0)
                || entrada.base.scaling_level == Some(0)
                || dados.insert(chave.clone(), entrada).is_some()
            {
                return Err(ErroMetadados::Campo);
            }
        }
        for campeao in campeoes {
            let nomes = campeao.nomes().map(normalizar);
            if let Some(entrada) = nomes.iter().find_map(|nome| dados.get(nome)).cloned() {
                for nome in nomes.into_iter().filter(|nome| !nome.is_empty()) {
                    dados.entry(nome).or_insert_with(|| entrada.clone());
                }
            }
        }
        Ok(Self(dados, itens))
    }

    pub(crate) fn item(&self, id: u32) -> Option<&ItemLocal> {
        self.1.get(&id)
    }

    pub(crate) fn draft(&self, campeao: &Campeao) -> Option<&EntradaCompleta> {
        campeao
            .nomes()
            .into_iter()
            .find_map(|nome| self.0.get(&normalizar(nome)))
    }

    pub(crate) fn obter(&self, jogador: &Jogador) -> Entrada {
        self.0
            .get(&normalizar(jogador.nome_campeao()))
            .or_else(|| self.0.get(&normalizar(&jogador.champion_name)))
            .map(|registro| registro.base)
            .unwrap_or_default()
    }
}
