use super::{Contexto, Detalhe, Evento, Fragmento, Selecao};
use crate::dados::{Rota, equipe, normalizar};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct CoachRota {
    ultimos: BTreeMap<&'static str, f64>,
    cs_jungle: Option<(u32, f64)>,
    ocioso: u8,
    inimigo_morto: bool,
    dragao_tp: Option<f64>,
}

impl CoachRota {
    pub(super) fn avaliar(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>) {
        let Some(rota) = c.rota else {
            return;
        };
        let vivo = c.local.is_dead == Some(false);
        if vivo
            && let Some(hp) = c
                .snap
                .active_player
                .champion_stats
                .vida()
                .filter(|hp| *hp > 0.2)
        {
            let ga = c.tempo < 840.0
                && hp <= 0.4
                && c.local.items.as_ref().is_some_and(|itens| {
                    itens
                        .iter()
                        .any(|i| i.id == 3026 || normalizar(&i.display_name) == "anjoguardiao")
                });
            if ga {
                self.falar(
                    c,
                    saida,
                    "coach_role.ga_low_hp_warning",
                    300.0,
                    Detalhe::Nenhum,
                );
            }
            if c.tempo <= 480.0
                && hp <= 0.35
                && c.local
                    .tem_feitico("summonerbarrier", &["Barrier", "Barreira"])
            {
                self.falar(
                    c,
                    saida,
                    "coach_role.barrier_warning",
                    180.0,
                    Detalhe::Nenhum,
                );
            }
        }
        match rota {
            Rota::Atirador => self.adc(c, saida),
            Rota::Selva => self.selva(c, saida),
            Rota::Meio => self.meio(c, saida),
            Rota::Suporte => self.suporte(c, saida, vivo),
            Rota::Topo => self.topo(c, saida, vivo),
        }
    }

    fn adc(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>) {
        let s = &c.local.scores;
        if (480.0..=720.0).contains(&c.tempo)
            && !self.ultimos.contains_key("adc_cs")
            && let Some(cs) = s.creep_score
        {
            let numero = (60.0 * f64::from(cs) / c.tempo).round() as u32;
            let par = match numero {
                8.. => Some(("coach_role.adc_cs_great", Detalhe::Farm(numero))),
                6..=7 => Some(("coach_role.adc_cs_ok", Detalhe::Farm(numero))),
                _ => s.kills.zip(s.deaths).map(|(k, d)| {
                    if k > d {
                        ("coach_role.adc_cs_low_kda", Detalhe::Farm(numero))
                    } else {
                        ("coach_role.adc_cs_low", Detalhe::Nenhum)
                    }
                }),
            };
            if let Some((chave, detalhe)) = par {
                self.ultimos.insert("adc_cs", c.tempo);
                self.falar(c, saida, chave, f64::INFINITY, detalhe);
            }
        }
        if c.tempo >= 600.0
            && c.snap
                .inimigos(c.local)
                .filter(|i| c.metadados.obter(i).tem_tag("ASSASSIN"))
                .count()
                >= 2
        {
            self.falar(
                c,
                saida,
                "coach_role.adc_assassin_warning",
                f64::INFINITY,
                Detalhe::Nenhum,
            );
        }
        if c.tempo >= 720.0
            && s.kills
                .zip(s.deaths)
                .is_some_and(|(k, d)| k >= 5 && d >= 2 && k.saturating_sub(d) <= 3)
        {
            self.falar(
                c,
                saida,
                "coach_role.adc_patience_tip",
                f64::INFINITY,
                Detalhe::Nenhum,
            );
        }
    }

    fn selva(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>) {
        if (80.0..=120.0).contains(&c.tempo) {
            self.falar(
                c,
                saida,
                "coach_role.jg_early_map_tip",
                f64::INFINITY,
                Detalhe::Nenhum,
            );
        }
        if let Some(cs) = c.local.scores.creep_score {
            if c.tempo > 0.0 && c.tempo <= 480.0 && 60.0 * f64::from(cs) / c.tempo < 4.5 {
                self.falar(
                    c,
                    saida,
                    "coach_role.jg_farm_low",
                    f64::INFINITY,
                    Detalhe::Nenhum,
                );
            }
            if c.tempo >= 70.0 {
                let (base, tempo) = *self.cs_jungle.get_or_insert((cs, c.tempo));
                if cs > base {
                    self.cs_jungle = Some((cs, c.tempo));
                } else if c.tempo - tempo >= 100.0 && self.ocioso < 3 {
                    self.cs_jungle = Some((cs, c.tempo));
                    self.ocioso += 1;
                    self.falar(c, saida, "coach_role.jg_smite_idle", 0.0, Detalhe::Nenhum);
                }
            }
        } else {
            self.cs_jungle = None;
        }
        let lado = equipe(&c.local.team);
        if (300.0..=1200.0).contains(&c.tempo)
            && let Some(aliado) = c.snap.all_players.iter().find(|j| {
                lado.is_some()
                    && equipe(&j.team) == lado
                    && matches!(j.rota(), Some(Rota::Topo | Rota::Meio | Rota::Atirador))
                    && j.scores
                        .deaths
                        .zip(j.scores.kills)
                        .is_some_and(|(d, k)| d >= 5 && d.saturating_sub(k) > 2)
                    && !j.nome_campeao().is_empty()
            })
        {
            let chave = "coach_role.jg_losing_lane";
            if self.falar(
                c,
                saida,
                chave,
                f64::INFINITY,
                composto(
                    vec![],
                    vec![
                        Fragmento::Campeao(aliado.nome_campeao().into()),
                        Fragmento::Chave("coach_role.jg_losing_lane.3"),
                    ],
                ),
            ) {
                restringir(saida, chave, &[1, 2]);
            }
        }
    }

    fn meio(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>) {
        if (480.0..=1500.0).contains(&c.tempo)
            && let Some(adv) = c
                .snap
                .oponente(c.local)
                .and_then(|i| c.local.scores.creep_score.zip(i.scores.creep_score))
                .map(|(a, b)| a.saturating_sub(b))
                .filter(|&n| n >= 15)
            && self.falar(
                c,
                saida,
                "coach_role.mid_roam_reminder",
                120.0,
                Detalhe::Farm(adv.min(100)),
            )
        {
            restringir(saida, "coach_role.mid_roam_reminder", &[3]);
        }
        if c.tempo >= 270.0
            && let Some(restante) = agenda(c.tempo).filter(|t| *t > 20.0 && *t <= 45.0)
        {
            self.falar(
                c,
                saida,
                "coach_role.mid_obj_priority.1",
                60.0,
                composto(
                    vec![],
                    vec![
                        Fragmento::Numero(restante.ceil() as u32),
                        Fragmento::Chave("coach_role.mid_obj_priority.2"),
                    ],
                ),
            );
        }
    }

    fn suporte(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>, vivo: bool) {
        let k = "coach_role.sup_vision_low";
        if c.tempo >= 420.0
            && let Some(score) = c
                .local
                .scores
                .ward_score
                .filter(|s| s.is_finite() && *s >= 0.0 && *s < (c.tempo / 60.0 / 3.0) * 0.6)
            && self.falar(
                c,
                saida,
                k,
                180.0,
                composto(
                    vec![],
                    vec![
                        Fragmento::Numero(score.round() as u32),
                        Fragmento::Chave("coach_role.sup_vision_low.2"),
                    ],
                ),
            )
        {
            restringir(saida, k, &[1]);
        }
        if vivo
            && (420.0..=800.0).contains(&c.tempo)
            && c.local.level.is_some_and(|n| n >= 6)
            && [Rota::Atirador, Rota::Suporte].into_iter().all(|rota| {
                c.snap
                    .inimigos(c.local)
                    .any(|i| i.rota() == Some(rota) && i.is_dead == Some(true))
            })
        {
            self.falar(
                c,
                saida,
                "coach_role.sup_roam_timing",
                90.0,
                Detalhe::Nenhum,
            );
        }
    }

    fn topo(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>, vivo: bool) {
        if let Some(jg) = c
            .snap
            .inimigos(c.local)
            .find(|j| j.rota() == Some(Rota::Selva))
        {
            let chave = "coach_role.top_jg_dead";
            if jg.is_dead == Some(false) {
                self.inimigo_morto = false;
            }
            if jg.is_dead == Some(true)
                && vivo
                && (180.0..=900.0).contains(&c.tempo)
                && !self.inimigo_morto
                && let Some(respawn) = jg.respawn_timer.filter(|t| t.is_finite() && *t >= 5.0)
            {
                self.inimigo_morto = true;
                self.falar(
                    c,
                    saida,
                    chave,
                    0.0,
                    composto(
                        vec![],
                        vec![
                            Fragmento::Numero((respawn.floor() as u32).min(100)),
                            Fragmento::Chave("coach_role.top_jg_dead.4"),
                        ],
                    ),
                );
                restringir(saida, chave, &[1, 2, 3]);
            }
        }
        let mortos = c
            .snap
            .inimigos(c.local)
            .filter(|i| i.is_dead == Some(true))
            .count();
        if vivo && c.tempo <= 1200.0 && mortos >= 2 {
            self.falar(
                c,
                saida,
                "coach_role.top_splitpush",
                90.0,
                Detalhe::Nivel(mortos as u32),
            );
        }
        if c.local
            .tem_feitico("summonerteleport", &["Teleport", "Teleporte"])
            && let Some(marca) = proxima(c.tempo, 300.0, 300.0).filter(|t| *t <= 2100.0)
            && marca - c.tempo > 30.0
            && marca - c.tempo <= 60.0
            && self.dragao_tp != Some(marca)
        {
            self.dragao_tp = Some(marca);
            self.falar(
                c,
                saida,
                "coach_role.top_tp_obj_reminder",
                0.0,
                Detalhe::Nenhum,
            );
        }
    }

    fn falar(
        &mut self,
        c: &Contexto<'_>,
        saida: &mut Vec<Evento>,
        chave: &'static str,
        intervalo: f64,
        detalhe: Detalhe,
    ) -> bool {
        if self
            .ultimos
            .get(chave)
            .is_some_and(|t| c.tempo - t < intervalo)
        {
            return false;
        }
        self.ultimos.insert(chave, c.tempo);
        let mut evento = Evento::grupo("coach_role", chave, c.tempo, 3.0);
        evento.detalhe = detalhe;
        saida.push(evento);
        true
    }
}

fn restringir(saida: &mut [Evento], grupo: &str, numeros: &'static [u8]) {
    if let Some(evento) = saida.last_mut() {
        evento.selecao = Some(Selecao::Variantes {
            grupo: grupo.into(),
            numeros,
        });
    }
}

fn composto(antes: Vec<Fragmento>, depois: Vec<Fragmento>) -> Detalhe {
    Detalhe::Composto { antes, depois }
}

fn proxima(tempo: f64, inicio: f64, periodo: f64) -> Option<f64> {
    let marca = inicio + ((tempo - inicio) / periodo).ceil().max(0.0) * periodo;
    (marca >= tempo).then_some(marca)
}

fn agenda(tempo: f64) -> Option<f64> {
    [
        proxima(tempo, 300.0, 300.0).filter(|t| *t <= 2100.0),
        proxima(tempo, 1200.0, 360.0),
    ]
    .into_iter()
    .flatten()
    .map(|t| t - tempo)
    .filter(|t| *t > 20.0)
    .min_by(f64::total_cmp)
}
