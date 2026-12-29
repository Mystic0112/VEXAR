use super::{Detalhe, Evento, Selecao, cruzou};
use crate::{
    config::Config,
    dados::{Jogador, Registro, Rota, Snapshot, equipe},
};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Objetivo {
    Dragao,
    Vastilavas,
    Arauto,
    Baron,
    Elder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Momento {
    Em60,
    Em30,
    Agora,
}

// Classificação pela redação de dragon_spawn_60_role.N.
// ADC 1–6; top 7–12; mid 13–15; selva 16–18; suporte 19–21.
// 7–9 e 12 requerem TP (7–8 também vantagem/situação de top); 16 e 18
// falam de Smite. O Live Client não confirma disponibilidade do feitiço.
const DRAGAO_POR_ROTA: &[(Rota, &[u8])] = &[
    (Rota::Atirador, &[1, 2, 3, 4, 5, 6]),
    (Rota::Topo, &[10, 11]),
    (Rota::Meio, &[13, 14, 15]),
    (Rota::Selva, &[17]),
    (Rota::Suporte, &[19, 20, 21]),
];

const BARON_30: &[u8] = &[4, 5, 6];
const ELDER_30: &[u8] = &[4, 5, 6];
const HERALD_60: &[u8] = &[1, 3]; // A variante 2 afirma uma distância fixa para o Baron.
const BARON_ROUBADO: &[u8] = &[2]; // A variante 1 atribui o roubo ao Smite.
const ELDER_ALIADO: &[u8] = &[4, 5, 6];
const ELDER_ALIADO_ALMA: &[u8] = &[1, 2, 3, 4, 5, 6];
const ELDER_INIMIGO: &[u8] = &[4, 6];
const ELDER_INIMIGO_ALMA: &[u8] = &[1, 2, 3, 4, 6];
const ELDER_ROUBADO_ALIADO: &[u8] = &[4];
const ELDER_ROUBADO_ALIADO_ALMA: &[u8] = &[1, 2, 4];
const ELDER_ROUBADO_INIMIGO: &[u8] = &[3, 4];
const ELDER_ROUBADO_INIMIGO_ALMA: &[u8] = &[1, 2, 3, 4];

struct Mapa {
    dragao: Option<f64>,
    vastilavas: Option<f64>,
    arauto: Option<f64>,
    baron: Option<f64>,
    elder: Option<f64>,
    dragoes: [u32; 2],
    grubs: [u8; 2],
    grubs_mortas: u8,
    torres: [i32; 2],
    alma: Option<usize>,
    contagem_confiavel: bool,
    torres_vistas: HashSet<String>,
    marcos_torres: HashSet<i32>,
}

impl Mapa {
    fn novo(config: &Config) -> Self {
        let t = &config.tempos;
        Self {
            dragao: Some(t.dragao_spawn.into()),
            vastilavas: Some(t.vastilavas_spawn.into()),
            arauto: Some(t.arauto_spawn.into()),
            baron: Some(t.baron_spawn.into()),
            elder: None,
            dragoes: [0; 2],
            grubs: [0; 2],
            grubs_mortas: 0,
            alma: None,
            contagem_confiavel: true,
            torres: [0; 2],
            torres_vistas: HashSet::new(),
            marcos_torres: HashSet::new(),
        }
    }

    fn capturar(
        &mut self,
        evento: &Registro,
        captura: Captura,
        contexto: &Contexto<'_>,
        saida: &mut Vec<Evento>,
    ) {
        let config = contexto.config;
        let tempo = evento.tempo.unwrap_or_default();
        let time = contexto
            .atual
            .por_nome(&evento.killer_name)
            .and_then(|j| equipe(&j.team))
            .or_else(|| lado_estrutura(&evento.killer_name));
        let aliado = time.zip(contexto.meu_time).map(|(time, meu)| time == meu);
        let roubo = evento.stolen == Some(true);
        let mut extra = None;
        let mut alma_conquistada = None;
        let selecao = match captura.objetivo {
            Objetivo::Dragao => {
                if let Some(time) = time {
                    self.dragoes[time] += 1;
                    let total = self.dragoes[time];
                    if self.contagem_confiavel && self.alma.is_none() {
                        if total == 4 {
                            self.alma = Some(time);
                            self.elder = Some(tempo + f64::from(config.tempos.elder_respawn));
                            alma_conquistada = aliado.map(|aliado| alma(aliado, captura.tipo));
                        } else if total == 3 {
                            extra = aliado
                                .map(|aliado| {
                                    if aliado {
                                        "objectives.soul_point_own"
                                    } else {
                                        "objectives.soul_point_enemy"
                                    }
                                })
                                .map(grupo);
                        }
                    }
                } else {
                    // Um dragão sem equipe impede inferir a alma pelo placar.
                    self.contagem_confiavel = false;
                }
                self.dragao = if self.alma.is_some() {
                    None
                } else {
                    Some(tempo + f64::from(config.tempos.dragao_respawn))
                };
                // As duas falas de roubo aliado afirmam Smite. A fala por tipo continua factual.
                aliado.map(|aliado| {
                    grupo(format!(
                        "objectives.dragon_{}_{}",
                        if aliado { "ally" } else { "enemy" },
                        captura.tipo
                    ))
                })
            }
            Objetivo::Baron => {
                self.baron = Some(tempo + f64::from(config.tempos.baron_respawn));
                aliado.map(|aliado| match (aliado, roubo) {
                    (true, true) => variantes("objectives.baron_secured_stolen", BARON_ROUBADO),
                    (false, true) => grupo("objectives.baron_lost_stolen"),
                    (true, false) => grupo("objectives.baron_secured"),
                    (false, false) => grupo("objectives.baron_lost"),
                })
            }
            Objetivo::Arauto => {
                self.arauto = None;
                aliado.map(|aliado| {
                    grupo(if aliado {
                        "objectives.herald_secured"
                    } else {
                        "objectives.herald_lost"
                    })
                })
            }
            Objetivo::Elder => {
                self.dragao = None;
                self.elder = Some(tempo + f64::from(config.tempos.elder_respawn));
                let tem_alma = time.is_some() && time == self.alma;
                aliado.map(|aliado| match (aliado, roubo, tem_alma) {
                    (true, true, false) => {
                        variantes("objectives.elder_ally_stolen", ELDER_ROUBADO_ALIADO)
                    }
                    (true, true, true) => {
                        variantes("objectives.elder_ally_stolen", ELDER_ROUBADO_ALIADO_ALMA)
                    }
                    (false, true, false) => {
                        variantes("objectives.elder_enemy_stolen", ELDER_ROUBADO_INIMIGO)
                    }
                    (false, true, true) => {
                        variantes("objectives.elder_enemy_stolen", ELDER_ROUBADO_INIMIGO_ALMA)
                    }
                    (true, false, false) => {
                        variantes("objectives.elder_ally_secured", ELDER_ALIADO)
                    }
                    (true, false, true) => {
                        variantes("objectives.elder_ally_secured", ELDER_ALIADO_ALMA)
                    }
                    (false, false, false) => {
                        variantes("objectives.elder_enemy_secured", ELDER_INIMIGO)
                    }
                    (false, false, true) => {
                        variantes("objectives.elder_enemy_secured", ELDER_INIMIGO_ALMA)
                    }
                })
            }
            Objetivo::Vastilavas => self.vastilava(aliado),
        };
        if contexto.novo(evento) {
            saida.push(Evento {
                categoria: "objectives",
                selecao: alma_conquistada.or(selecao),
                tempo,
                ate: tempo + 22.0,
                detalhe: Detalhe::Captura {
                    objetivo: captura.objetivo,
                    aliado,
                    roubado: evento.stolen,
                    tipo: captura.tipo.into(),
                },
            });
            if let Some(selecao) = extra {
                let mut evento = Evento::grupo("objectives", "", tempo, 28.0);
                evento.selecao = Some(selecao);
                saida.push(evento);
            }
        }
    }

    fn vastilava(&mut self, aliado: Option<bool>) -> Option<Selecao> {
        if self.grubs_mortas >= 3 {
            return None;
        }
        self.grubs_mortas += 1;
        if self.grubs_mortas == 3 {
            self.vastilavas = None;
        }
        let aliado = aliado?;
        self.grubs[usize::from(!aliado)] += 1;
        if self.grubs.iter().sum::<u8>() != self.grubs_mortas {
            return None;
        }
        let chave = match (self.grubs, aliado) {
            ([1, 0], _) => "objectives.grubs_ally_1",
            ([2, 0], _) => "objectives.grubs_ally_2",
            ([3, 0], _) => "objectives.grubs_ally_3",
            ([0, 1], _) => "objectives.grubs_enemy_1",
            ([0, 2], _) => "objectives.grubs_enemy_2",
            ([0, 3], _) => "objectives.grubs_enemy_3",
            ([1, 1], _) => "objectives.grubs_split_one_left",
            ([2, 1] | [1, 2], true) => "objectives.grubs_ended_ally",
            ([2, 1] | [1, 2], false) => "objectives.grubs_ended_enemy",
            _ => return None,
        };
        Some(grupo(chave))
    }

    fn estrutura(&mut self, r: &Registro, contexto: &Contexto<'_>, saida: &mut Vec<Evento>) {
        let tempo = r.tempo.unwrap_or_default();
        let nome = match r.nome.as_str() {
            "TurretKilled" => &r.turret_killed,
            "InhibKilled" => &r.inhib_killed,
            _ => return,
        };
        let dono = lado_estrutura(nome).or_else(|| {
            contexto
                .atual
                .por_nome(&r.killer_name)
                .and_then(|j| equipe(&j.team))
                .map(|lado| 1 - lado)
        });
        let (Some(dono), Some(meu)) = (dono, contexto.meu_time) else {
            return;
        };
        if r.nome == "InhibKilled" {
            if contexto.novo(r) {
                let chave = if dono == meu {
                    "objectives.inhib_lost"
                } else {
                    "objectives.inhib_taken"
                };
                saida.push(Evento::grupo("objectives", chave, tempo, 18.0));
            }
        } else if !nome.is_empty() && self.torres_vistas.insert(nome.to_ascii_lowercase()) {
            self.torres[dono] += 1;
            if contexto.novo(r)
                && lado_estrutura(nome).is_some()
                && nome.to_ascii_uppercase().contains("_P1_")
            {
                let chave = if dono == meu {
                    "objectives.tower_base_lost"
                } else {
                    "objectives.tower_base_taken"
                };
                saida.push(Evento::grupo("objectives", chave, tempo, 12.0));
            }
            let diferenca = self.torres[1 - meu] - self.torres[meu];
            let chave = match diferenca {
                3 => "objectives.tower_advantage_3",
                5 => "objectives.tower_advantage_5",
                -3 => "objectives.tower_deficit_3",
                -5 => "objectives.tower_deficit_5",
                _ => return,
            };
            if self.marcos_torres.insert(diferenca) && contexto.novo(r) {
                saida.push(Evento::grupo("objectives", chave, tempo, 25.0));
            }
        }
    }

    fn avisos(&self, saida: &mut Vec<Evento>, contexto: &Contexto<'_>, antes: f64, agora: f64) {
        for (objetivo, nasce) in [
            (Objetivo::Dragao, self.dragao),
            (Objetivo::Vastilavas, self.vastilavas),
            (Objetivo::Arauto, self.arauto),
            (Objetivo::Baron, self.baron),
            (Objetivo::Elder, self.elder),
        ] {
            let Some(nasce) = nasce else {
                continue;
            };
            for (restante, momento) in [
                (0.0, Momento::Agora),
                (30.0, Momento::Em30),
                (60.0, Momento::Em60),
            ] {
                let marco = nasce - restante;
                let ate = marco
                    + if objetivo == Objetivo::Vastilavas {
                        5.0
                    } else if momento == Momento::Agora {
                        7.0
                    } else {
                        15.0
                    };
                if objetivo == Objetivo::Vastilavas
                    && (momento == Momento::Agora
                        || !matches!(
                            contexto.atual.jogador().and_then(Jogador::rota),
                            Some(Rota::Topo | Rota::Selva | Rota::Meio)
                        ))
                {
                    continue;
                }
                if !cruzou(antes, agora, marco) || agora >= ate {
                    continue;
                }
                saida.push(Evento {
                    categoria: "objectives",
                    selecao: aviso(objetivo, momento, contexto),
                    tempo: marco,
                    ate,
                    detalhe: Detalhe::Nascimento { objetivo, momento },
                });
                break;
            }
        }
    }
}

struct Contexto<'a> {
    atual: &'a Snapshot,
    novos: &'a [&'a Registro],
    config: &'a Config,
    meu_time: Option<usize>,
}

impl Contexto<'_> {
    fn novo(&self, registro: &Registro) -> bool {
        self.novos.iter().any(|&r| std::ptr::eq(r, registro))
    }
}

pub(super) fn avaliar(
    saida: &mut Vec<Evento>,
    atual: &Snapshot,
    historico: &[&Registro],
    novos: &[&Registro],
    config: &Config,
    antes: f64,
    agora: f64,
) {
    let meu_time = atual.jogador().and_then(|j| equipe(&j.team));
    let contexto = Contexto {
        atual,
        novos,
        config,
        meu_time,
    };
    let mut mapa = Mapa::novo(config);
    for &r in historico {
        if let Some(captura) = Captura::de(r) {
            mapa.capturar(r, captura, &contexto, saida);
        } else if r.nome == "Ace"
            && contexto.novo(r)
            && meu_time.is_some()
            && equipe(&r.acing_team)
                .or_else(|| atual.por_nome(&r.acer).and_then(|j| equipe(&j.team)))
                == meu_time
        {
            let mut evento = Evento::grupo(
                "objectives",
                "objectives.ace_we_got",
                r.tempo.unwrap_or(agora),
                15.0,
            );
            evento.selecao = Some(variantes("objectives.ace_we_got", &[1, 3]));
            saida.push(evento);
        } else {
            mapa.estrutura(r, &contexto, saida);
        }
    }
    if !historico.iter().any(|r| r.nome == "GameEnd") {
        mapa.avisos(saida, &contexto, antes, agora);
    }
}

struct Captura {
    objetivo: Objetivo,
    tipo: &'static str,
}

impl Captura {
    fn de(r: &Registro) -> Option<Self> {
        let (objetivo, tipo) = match r.nome.as_str() {
            "DragonKill" => match r.dragon_type.to_ascii_lowercase().as_str() {
                "elder" => (Objetivo::Elder, "elder"),
                "air" | "cloud" => (Objetivo::Dragao, "nuvem"),
                "earth" | "mountain" => (Objetivo::Dragao, "montanha"),
                "fire" | "infernal" => (Objetivo::Dragao, "infernal"),
                "water" | "ocean" => (Objetivo::Dragao, "oceano"),
                "hextech" => (Objetivo::Dragao, "hextech"),
                "chemtech" => (Objetivo::Dragao, "chemtech"),
                _ => (Objetivo::Dragao, "generic"),
            },
            "ElderDragonKill" => (Objetivo::Elder, "elder"),
            "BaronKill" => (Objetivo::Baron, ""),
            "HeraldKill" => (Objetivo::Arauto, ""),
            "HordeKill" | "VoidGrubKill" => (Objetivo::Vastilavas, ""),
            _ => return None,
        };
        Some(Self { objetivo, tipo })
    }
}

fn lado_estrutura(nome: &str) -> Option<usize> {
    let nome = nome.to_ascii_lowercase();
    let mut partes = nome.split('_');
    let prefixo = partes.next()?;
    if matches!(
        prefixo,
        "turret" | "barracks" | "minion" | "inhibitor" | "torder" | "tchaos"
    ) {
        let lado = if matches!(prefixo, "torder" | "tchaos") {
            prefixo
        } else {
            partes.next()?
        };
        equipe(
            lado.strip_prefix('t')
                .filter(|l| matches!(*l, "order" | "chaos"))
                .unwrap_or(lado),
        )
    } else {
        None
    }
}

fn alma(aliado: bool, tipo: &str) -> Selecao {
    let numeros: &[u8] = match tipo {
        "nuvem" => &[1, 2],
        "infernal" => &[3, 4],
        "oceano" => &[5, 6],
        "montanha" => &[7, 8],
        "hextech" => &[9, 10],
        // Os clipes Chemtech atribuem invisibilidade ou ressurreição sem confirmação.
        _ => {
            return grupo(if aliado {
                "objectives.soul_own"
            } else {
                "objectives.soul_enemy"
            });
        }
    };
    variantes(
        if aliado {
            "objectives.soul_own_typed"
        } else {
            "objectives.soul_enemy_typed"
        },
        numeros,
    )
}

fn grupo(chave: impl Into<String>) -> Selecao {
    Selecao::Grupo(chave.into())
}

fn variantes(chave: &str, numeros: &'static [u8]) -> Selecao {
    Selecao::Variantes {
        grupo: chave.into(),
        numeros,
    }
}

fn aviso(objetivo: Objetivo, momento: Momento, contexto: &Contexto<'_>) -> Option<Selecao> {
    use Momento::{Agora, Em30, Em60};
    use Objetivo::{Arauto, Baron, Dragao, Elder, Vastilavas};
    Some(match (objetivo, momento) {
        (Dragao, Em60) => {
            let rota = contexto.atual.jogador().and_then(Jogador::rota);
            match DRAGAO_POR_ROTA.iter().find(|(r, _)| Some(*r) == rota) {
                Some((_, numeros)) => variantes("objectives.dragon_spawn_60_role", numeros),
                None => grupo("objectives.dragon_spawn_60"),
            }
        }
        (Dragao, Em30) => grupo("objectives.dragon_spawn_30"),
        (Dragao | Baron, Agora) => {
            let jogador = contexto.atual.jogador()?;
            if !jogador.tem_smite() {
                return None;
            }
            grupo(if objetivo == Dragao {
                "objectives.dragon_spawned"
            } else {
                "objectives.baron_spawned"
            })
        }
        (Vastilavas, Em60) => grupo("objectives.grubs_spawn_60"),
        (Vastilavas, Em30) => grupo("objectives.grubs_spawn_30"),
        (Arauto, Em60) => variantes("objectives.herald_spawn_60", HERALD_60),
        (Arauto, Em30)
            if contexto
                .config
                .tempos
                .baron_spawn
                .saturating_sub(contexto.config.tempos.arauto_spawn)
                > 300 =>
        {
            variantes("objectives.herald_spawn_30", &[2])
        }
        (Arauto, Em30) => grupo("objectives.herald_spawn_30"),
        (Baron, Em60) => grupo("objectives.baron_60"),
        (Baron, Em30) => variantes("objectives.baron_spawn_30", BARON_30),
        (Elder, Em60) => grupo("objectives.elder_spawn_60"),
        (Elder, Em30) => variantes("objectives.elder_spawn_30", ELDER_30),
        (Vastilavas | Arauto | Elder, Agora) => return None,
    })
}
