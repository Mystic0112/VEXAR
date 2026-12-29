use crate::{
    config::Config,
    eventos::{Detalhe, Evento, Objetivo},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, VecDeque},
    time::Duration,
};

pub trait Relogio {
    fn agora(&self) -> Duration;
}

const LIMITE_FILA: usize = 128;

struct Pendente {
    evento: Evento,
    expira: Duration,
}

pub struct Coach<R> {
    relogio: R,
    fila: VecDeque<Pendente>,
    ultimas: BTreeMap<&'static str, Duration>,
    terminou: Option<Duration>,
    tocando: bool,
    corte_confirmado: bool,
}

impl<R: Relogio> Coach<R> {
    pub fn novo(relogio: R) -> Self {
        Self {
            relogio,
            fila: VecDeque::new(),
            ultimas: BTreeMap::new(),
            terminou: None,
            tocando: false,
            corte_confirmado: false,
        }
    }

    pub fn receber(
        &mut self,
        eventos: impl IntoIterator<Item = Evento>,
        tempo: f64,
        config: &Config,
    ) {
        let agora = self.relogio.agora();
        for evento in eventos {
            if let Detalhe::Captura { objetivo, .. } | Detalhe::Nascimento { objetivo, .. } =
                &evento.detalhe
            {
                self.cancelar_nascimento(*objetivo);
            }
            if evento.selecao.is_none()
                || !config.ativo
                || !config.categoria_ligada(evento.categoria)
            {
                continue;
            }
            let (grupo, ttl, intervalo) = politica(&evento);
            if !self.liberado(grupo, intervalo, agora, config) {
                continue;
            }
            let restante = evento.ate - tempo;
            let Ok(restante) = Duration::try_from_secs_f64(restante) else {
                continue;
            };
            if restante.is_zero() {
                continue;
            }
            let validade = if ttl == 0 {
                restante
            } else {
                restante.min(Duration::from_secs(ttl))
            };
            let pendente = Pendente {
                evento,
                expira: agora.saturating_add(validade),
            };
            if let Some(anterior) = self.fila.iter_mut().find(|p| {
                p.evento.chave() == pendente.evento.chave()
                    && p.evento.categoria == pendente.evento.categoria
                    && p.evento.detalhe == pendente.evento.detalhe
            }) {
                *anterior = pendente;
            } else {
                self.fila.push_back(pendente);
            }
            if self.fila.len() > LIMITE_FILA
                && let Some((i, _)) = self
                    .fila
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, p)| prioridade(&p.evento))
            {
                self.fila.remove(i);
            }
        }
    }

    fn cancelar_nascimento(&mut self, capturado: Objetivo) {
        self.fila.retain(|p| !matches!(p.evento.detalhe, Detalhe::Nascimento { objetivo, .. } if objetivo == capturado));
    }

    fn valida(p: &Pendente, config: &Config, tempo: f64, agora: Duration) -> bool {
        config.ativo
            && config.categoria_ligada(p.evento.categoria)
            && (resultado(&p.evento) || p.evento.ate > tempo)
            && p.expira > agora
    }

    fn liberado(
        &self,
        grupo: &'static str,
        segundos: u64,
        agora: Duration,
        config: &Config,
    ) -> bool {
        let segundos = match grupo {
            "champion_tip" | "enemy_tip" => config
                .cooldowns
                .por_categoria
                .get(grupo)
                .map_or(segundos, |s| u64::from(*s)),
            _ => segundos,
        };
        self.ultimas
            .get(grupo)
            .is_none_or(|t| agora.saturating_sub(*t) >= Duration::from_secs(segundos))
    }

    pub fn proximo(&mut self, config: &Config, tempo: f64) -> Option<Evento> {
        let agora = self.relogio.agora();
        self.fila.retain(|p| Self::valida(p, config, tempo, agora));
        let disponivel = self.disponivel(config);
        let i = self
            .fila
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                let (grupo, _, intervalo) = politica(&p.evento);
                (disponivel || (!self.tocando && self.corte_confirmado && urgente(&p.evento)))
                    && self.liberado(grupo, intervalo, agora, config)
            })
            .min_by_key(|(i, p)| (Reverse(prioridade(&p.evento)), *i))
            .map(|(i, _)| i)?;
        self.fila.remove(i).map(|p| p.evento)
    }

    pub fn tem_urgente(&self, config: &Config, tempo: f64) -> bool {
        let agora = self.relogio.agora();
        self.fila.iter().any(|p| {
            let (grupo, _, intervalo) = politica(&p.evento);
            urgente(&p.evento)
                && Self::valida(p, config, tempo, agora)
                && self.liberado(grupo, intervalo, agora, config)
        })
    }

    pub fn disponivel(&self, config: &Config) -> bool {
        !self.tocando
            && self.terminou.is_none_or(|fim| {
                self.relogio.agora().saturating_sub(fim)
                    >= Duration::from_secs(config.cooldowns.intervalo_minimo.into())
            })
    }

    pub fn iniciou(&mut self, evento: &Evento) {
        self.iniciou_manual();
        self.ultimas
            .insert(politica(evento).0, self.relogio.agora());
    }

    pub(crate) fn iniciou_manual(&mut self) {
        self.tocando = true;
        self.corte_confirmado = false;
    }

    pub fn terminou(&mut self) {
        self.tocando = false;
        self.corte_confirmado = false;
        self.terminou = Some(self.relogio.agora());
    }

    pub fn interrompeu(&mut self) {
        self.terminou();
        self.corte_confirmado = true;
    }

    pub fn limpar(&mut self) {
        self.fila.clear();
        self.ultimas.clear();
        self.corte_confirmado = false;
    }

    pub(crate) fn fim_partida(&mut self) {
        self.fila.retain(|p| resultado(&p.evento));
        self.ultimas.clear();
        self.corte_confirmado = false;
    }

    pub(crate) fn limpar_selecao(&mut self) {
        self.desativar(crate::selecao::CATEGORIA);
        for grupo in ["champ_select", "champ_select_pick", "champ_select_comp"] {
            self.ultimas.remove(grupo);
        }
    }

    pub(crate) fn invalidar_turno(&mut self) {
        self.fila
            .retain(|p| !crate::selecao::fala_de_turno(&p.evento));
    }

    pub fn desativar(&mut self, categoria: &str) {
        self.fila.retain(|p| p.evento.categoria != categoria);
    }
}

fn resultado(evento: &Evento) -> bool {
    matches!(evento.chave(), Some("system.win" | "system.loss"))
}

pub fn urgente(evento: &Evento) -> bool {
    matches!(
        evento.chave(),
        Some(
            "jungle.spotted"
                | "mental.recall_urgent"
                | "coach_role.barrier_warning"
                | "coach_role.ga_low_hp_warning"
        )
    )
}

pub fn interrompivel(evento: &Evento) -> bool {
    !urgente(evento)
        && matches!(
            evento.categoria,
            "champion_tip" | "enemy_tip" | "tips" | "minimap" | "ward" | "coach_role" | "mental"
        )
}

fn prioridade(evento: &Evento) -> u8 {
    if urgente(evento) {
        4
    } else if matches!(evento.categoria, "jungle" | "objectives" | "kill")
        || evento
            .chave()
            .is_some_and(|c| c.starts_with("mental.recall_"))
    {
        3
    } else if matches!(evento.categoria, "system" | "build") {
        2
    } else {
        1
    }
}

fn politica(evento: &Evento) -> (&'static str, u64, u64) {
    let chave = evento.chave().unwrap_or_default();
    match evento.categoria {
        "kill" => {
            if matches!(
                chave,
                "kill.double_kill" | "kill.triple_kill" | "kill.quadra_clips" | "kill.penta_kill"
            ) {
                ("multikill", 6, 2)
            } else if matches!(
                chave,
                "kill.enemy_fed" | "kill.bounty_alert" | "kill.nemesis"
            ) {
                ("fed_alert", 6, 2)
            } else if chave.starts_with("kill.kda_") || chave.starts_with("kill.kill_") {
                ("kill_praise", 6, 2)
            } else {
                ("kill", 6, 1)
            }
        }
        "jungle" if chave == "jungle.spotted" => ("jungle_spotted", 3, 3),
        "jungle" if chave.starts_with("jungle.gank_warning_") => ("gank_warning", 5, 2),
        "jungle" => ("jungle", 5, 4),
        "objectives" if matches!(evento.detalhe, Detalhe::Nascimento { .. }) => ("obj_timer", 5, 2),
        "objectives" => ("objectives", 5, 2),
        "system" if chave.starts_with("system.opening") => ("opening", 15, 2),
        "system" => ("system", 0, 2),
        "minimap" if chave.starts_with("minimap.intro") => ("minimap_intro", 10, 2),
        "minimap" => ("minimap", 6, 2),
        "ward" => ("ward", 10, 5),
        "champ_select" if crate::selecao::fala_de_turno(evento) => ("champ_select_pick", 20, 1),
        "champ_select"
            if matches!(
                chave,
                "champ_select.team_needs_ad"
                    | "champ_select.team_needs_ap"
                    | "champ_select.enemy_tank_heavy"
                    | "champ_select.enemy_assassin_heavy"
                    | "champ_select.cleanse_generic"
            ) =>
        {
            ("champ_select_comp", 60, 2)
        }
        "champ_select" => ("champ_select", 20, 1),
        "coach_role" => ("role", 3, 3),
        "tips" => ("tips", 8, 2),
        "mental" if chave.starts_with("mental.recall_") => ("mental_recall", 10, 5),
        "mental" if chave.contains("spike") => ("mental_spike", 10, 5),
        "mental" if chave == "mental.early_trade_praise" => ("praise", 8, 2),
        "mental" if chave.starts_with("mental.respawn") => ("respawn", 8, 2),
        "mental" => ("mental", 20, 5),
        "build" if chave.starts_with("build.item_power") => ("build_spike", 10, 4),
        "build"
            if matches!(
                chave,
                "build.next_item" | "build.first_core_item" | "build.item_affordable"
            ) =>
        {
            ("build_next", 15, 4)
        }
        "build" if chave.starts_with("build.no_") => ("build_warn", 8, 4),
        "build" => ("build", 15, 4),
        outro => (outro, 0, 2),
    }
}
