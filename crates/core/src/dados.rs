//! Representação do Live Client e catálogo de nomes. Este módulo é puro.
use serde::{Deserialize, Deserializer};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Snapshot {
    pub game_data: DadosPartida,
    pub active_player: JogadorAtivo,
    pub all_players: Vec<Jogador>,
    pub events: Historico,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DadosPartida {
    pub game_time: Option<f64>,
    pub game_mode: String,
    pub game_type: String,
    pub map_number: u32,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JogadorAtivo {
    #[serde(flatten)]
    pub identidade: Identidade,
    pub current_gold: Option<f64>,
    pub level: Option<u32>,
    pub champion_stats: EstatisticasCampeao,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EstatisticasCampeao {
    pub current_health: Option<f64>,
    pub max_health: Option<f64>,
    pub resource_value: Option<f64>,
    pub resource_max: Option<f64>,
}

impl EstatisticasCampeao {
    pub(crate) fn vida(&self) -> Option<f64> {
        let (vida, max) = (self.current_health?, self.max_health?);
        (vida.is_finite() && max.is_finite() && vida > 0.0 && max > 0.0).then_some(vida / max)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Identidade {
    #[serde(alias = "riotID")]
    pub riot_id: String,
    #[serde(alias = "riotIDGameName", alias = "gameName")]
    pub riot_id_game_name: String,
    #[serde(alias = "riotIDTagLine", alias = "tagLine")]
    pub riot_id_tag_line: String,
    pub summoner_name: String,
}

impl Identidade {
    fn completo(&self) -> Option<String> {
        if self.riot_id.contains('#') {
            Some(self.riot_id.to_lowercase())
        } else if !self.riot_id_game_name.is_empty() && !self.riot_id_tag_line.is_empty() {
            Some(format!("{}#{}", self.riot_id_game_name, self.riot_id_tag_line).to_lowercase())
        } else {
            None
        }
    }

    fn nomes(&self) -> [&str; 3] {
        [&self.riot_id, &self.riot_id_game_name, &self.summoner_name]
    }

    fn corresponde(&self, nome: &str) -> bool {
        let nome = nome.trim().to_lowercase();
        if nome.is_empty() {
            return false;
        }
        if nome.contains('#')
            && let Some(completo) = self.completo()
        {
            return nome == completo;
        }
        self.nomes()
            .into_iter()
            .map(str::to_lowercase)
            .any(|outro| {
                outro == nome || (!nome.contains('#') && outro.split('#').next() == Some(&nome))
            })
            || self
                .completo()
                .is_some_and(|completo| completo.split('#').next() == Some(&nome))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Jogador {
    #[serde(flatten)]
    pub identidade: Identidade,
    pub champion_name: String,
    pub level: Option<u32>,
    pub raw_champion_name: String,
    pub position: String,
    pub team: String,
    pub is_dead: Option<bool>,
    pub respawn_timer: Option<f64>,
    pub scores: Placar,
    pub items: Option<Vec<Item>>,
    pub summoner_spells: Feiticos,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Feiticos {
    summoner_spell_one: Feitico,
    summoner_spell_two: Feitico,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Feitico {
    raw_display_name: String,
    display_name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Placar {
    pub kills: Option<u32>,
    pub deaths: Option<u32>,
    pub assists: Option<u32>,
    pub creep_score: Option<u32>,
    pub ward_score: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    #[serde(rename = "itemID", alias = "itemId")]
    pub id: u32,
    pub display_name: String,
    pub consumable: bool,
    pub count: Option<u32>,
    pub slot: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Historico {
    pub events: Vec<Registro>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Registro {
    #[serde(rename = "EventID", alias = "EventId")]
    pub id: Option<u64>,
    #[serde(rename = "EventName")]
    pub nome: String,
    #[serde(rename = "EventTime")]
    pub tempo: Option<f64>,
    pub killer_name: String,
    pub victim_name: String,
    pub assisters: Vec<String>,
    pub recipient: String,
    pub acer: String,
    pub acing_team: String,
    pub dragon_type: String,
    pub turret_killed: String,
    pub inhib_killed: String,
    pub kill_streak: u32,
    pub result: String,
    #[serde(deserialize_with = "booleano")]
    pub stolen: Option<bool>,
    #[serde(deserialize_with = "booleano")]
    pub shutdown: Option<bool>,
}

fn booleano<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Valor {
        Bool(bool),
        Texto(String),
    }
    Ok(match Option::<Valor>::deserialize(d)? {
        Some(Valor::Bool(valor)) => Some(valor),
        Some(Valor::Texto(valor)) if valor.eq_ignore_ascii_case("true") => Some(true),
        Some(Valor::Texto(valor)) if valor.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rota {
    Topo,
    Selva,
    Meio,
    Atirador,
    Suporte,
}

impl Jogador {
    pub(crate) fn nome_campeao(&self) -> &str {
        self.raw_champion_name
            .strip_prefix("game_character_displayname_")
            .filter(|nome| !nome.is_empty())
            .unwrap_or(&self.champion_name)
    }

    pub(crate) fn identificador(&self) -> Option<String> {
        self.identidade.completo().or_else(|| {
            self.identidade
                .nomes()
                .into_iter()
                .find(|nome| !nome.is_empty())
                .map(str::to_owned)
        })
    }

    pub(crate) fn tem_feitico(&self, codigo: &str, nomes: &[&str]) -> bool {
        [
            &self.summoner_spells.summoner_spell_one,
            &self.summoner_spells.summoner_spell_two,
        ]
        .into_iter()
        .any(|f| {
            f.raw_display_name.to_ascii_lowercase().contains(codigo)
                || nomes
                    .iter()
                    .any(|nome| f.display_name.eq_ignore_ascii_case(nome))
        })
    }

    pub fn tem_smite(&self) -> bool {
        [
            &self.summoner_spells.summoner_spell_one,
            &self.summoner_spells.summoner_spell_two,
        ]
        .into_iter()
        .any(|f| {
            f.raw_display_name
                .to_ascii_lowercase()
                .contains("summonersmite")
                || matches!(
                    f.display_name.to_ascii_lowercase().as_str(),
                    "smite" | "golpear"
                )
        })
    }

    pub fn rota(&self) -> Option<Rota> {
        Rota::de(&self.position)
    }
}

impl Rota {
    pub(crate) fn de(nome: &str) -> Option<Self> {
        match nome.to_ascii_uppercase().as_str() {
            "TOP" => Some(Rota::Topo),
            "JUNGLE" => Some(Rota::Selva),
            "MIDDLE" | "MID" => Some(Rota::Meio),
            "BOTTOM" | "BOT" | "ADC" => Some(Rota::Atirador),
            "UTILITY" | "SUPPORT" => Some(Rota::Suporte),
            _ => None,
        }
    }
}

impl Snapshot {
    pub fn tempo(&self) -> Option<f64> {
        self.game_data
            .game_time
            .filter(|tempo| tempo.is_finite() && *tempo >= 0.0)
    }

    pub fn classico(&self) -> bool {
        self.game_data.map_number == 11 && self.game_data.game_mode.eq_ignore_ascii_case("CLASSIC")
    }

    pub fn por_nome(&self, nome: &str) -> Option<&Jogador> {
        unico(
            self.all_players
                .iter()
                .filter(|j| j.identidade.corresponde(nome)),
        )
    }

    pub fn jogador(&self) -> Option<&Jogador> {
        if let Some(completo) = self.active_player.identidade.completo()
            && let Some(jogador) = self.por_nome(&completo)
        {
            return Some(jogador);
        }
        let nomes = self.active_player.identidade.nomes();
        unico(self.all_players.iter().filter(|j| {
            if let (Some(a), Some(b)) = (
                self.active_player.identidade.completo(),
                j.identidade.completo(),
            ) {
                return a == b;
            }
            nomes.iter().any(|nome| j.identidade.corresponde(nome))
        }))
    }

    pub fn e_jogador(&self, nome: &str, jogador: &Jogador) -> bool {
        self.por_nome(nome)
            .is_some_and(|outro| std::ptr::eq(outro, jogador))
    }

    pub(crate) fn inimigos<'a>(&'a self, jogador: &Jogador) -> impl Iterator<Item = &'a Jogador> {
        let meu = equipe(&jogador.team);
        self.all_players.iter().filter(move |outro| {
            meu.zip(equipe(&outro.team))
                .is_some_and(|(meu, outro)| meu != outro)
        })
    }

    pub fn oponente(&self, jogador: &Jogador) -> Option<&Jogador> {
        let rota = jogador.rota()?;
        let equipe = equipe(&jogador.team)?;
        unico(self.all_players.iter().filter(|j| {
            self::equipe(&j.team).is_some_and(|outro| outro != equipe) && j.rota() == Some(rota)
        }))
    }
}

fn unico<T>(mut itens: impl Iterator<Item = T>) -> Option<T> {
    let primeiro = itens.next()?;
    itens.next().is_none().then_some(primeiro)
}

pub(crate) fn equipe(nome: &str) -> Option<usize> {
    match nome.to_ascii_uppercase().as_str() {
        "ORDER" | "TEAM1" | "T1" | "T100" => Some(0),
        "CHAOS" | "TEAM2" | "T2" | "T200" => Some(1),
        _ => None,
    }
}

pub fn normalizar(nome: &str) -> String {
    nome.nfd()
        .filter(|c| !is_combining_mark(*c) && c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[derive(Clone, Debug, Deserialize)]
pub struct Campeao {
    #[serde(default)]
    pub id: Option<u32>,
    pub key: String,
    pub canonical: String,
    pub name_en: String,
    pub name_pt: String,
}

impl Campeao {
    pub(crate) fn nomes(&self) -> [&str; 4] {
        [&self.key, &self.canonical, &self.name_en, &self.name_pt]
    }

    pub(crate) fn corresponde(&self, nome: &str) -> bool {
        self.nomes()
            .into_iter()
            .any(|alias| normalizar(alias) == nome)
    }
}
