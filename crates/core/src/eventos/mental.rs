use super::{Contexto, Detalhe, Evento, Selecao};
use crate::dados::{Rota, equipe};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Mental {
    ultimo_recall: Option<f64>,
    recalls: u8,
    reset: bool,
    vantagem: Vantagem,
    spike_local: bool,
    spike_inimigo: bool,
    spike_inimigo_logo: bool,
    troca: Troca,
    ultimo_periodico: Option<f64>,
}

impl Mental {
    pub(super) fn consumir_reset(&mut self, tempo: f64, ouro: Option<f64>) -> bool {
        if !self.reset
            && (90.0..=300.0).contains(&tempo)
            && ouro.is_some_and(|ouro| ouro.is_finite() && ouro >= 1400.0)
        {
            self.reset = true;
            return true;
        }
        false
    }

    pub(super) fn avaliar(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>) {
        let vivo = c.local.is_dead == Some(false);
        let gold = c
            .snap
            .active_player
            .current_gold
            .filter(|ouro| ouro.is_finite());
        let vida = c.snap.active_player.champion_stats.vida();
        self.recall(c, vivo, gold, vida, saida);
        self.vantagem.avaliar(c, vivo, saida);
        if self.consumir_reset(c.tempo, gold)
            && let Some(rota) = c.rota
        {
            let chave = if rota == Rota::Selva {
                "mental.early_reset_jungle"
            } else {
                "mental.early_reset_lane"
            };
            saida.push(Evento::grupo("mental", chave, c.tempo, 10.0));
        }
        self.spikes(c, saida);
        self.troca.avaliar(c, vida, saida);
        self.periodico(c, saida);
    }

    fn recall(
        &mut self,
        c: &Contexto<'_>,
        vivo: bool,
        ouro: Option<f64>,
        vida: Option<f64>,
        saida: &mut Vec<Evento>,
    ) {
        let Some(vida) = vida.filter(|_| vivo && c.tempo >= 180.0 && self.recalls < 5) else {
            return;
        };
        if self.ultimo_recall.is_some_and(|t| c.tempo - t < 60.0) {
            return;
        }
        let stats = &c.snap.active_player.champion_stats;
        let sem_recurso = stats
            .resource_value
            .zip(stats.resource_max)
            .is_some_and(|(v, m)| {
                v.is_finite() && m.is_finite() && v >= 0.0 && m > 100.0 && v / m <= 0.15
            });
        let (chave, numeros) = if vida <= 0.25 && ouro.is_some_and(|v| v >= 800.0) {
            ("mental.recall_urgent", None)
        } else if vida <= 0.35 && sem_recurso {
            ("mental.recall_no_resources", None)
        } else if vida <= 0.50 && ouro.is_some_and(|v| v >= 2500.0) {
            let numeros: &'static [u8] = if c.rota == Some(Rota::Selva) {
                &[1]
            } else {
                &[2, 3]
            };
            ("mental.recall_gold_sitting", Some(numeros))
        } else {
            return;
        };
        self.ultimo_recall = Some(c.tempo);
        if !c.base {
            self.recalls += 1;
            emitir(saida, chave, numeros, c.tempo, 10.0);
        }
    }

    fn spikes(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>) {
        let scaling = c.metadados.obter(c.local).scaling_level;
        if !self.spike_local && c.tempo <= 900.0 && perto(c.local.level, scaling) {
            self.spike_local = true;
            emitir(saida, "mental.my_spike_soon_clips", None, c.tempo, 12.0);
        }
        if self.spike_inimigo || !(840.0..=960.0).contains(&c.tempo) {
            return;
        }
        let inimigos = || c.snap.inimigos(c.local);
        if c.tempo > 840.0
            && let Some(inimigo) = inimigos().find(|i| {
                i.level
                    .zip(c.metadados.obter(i).scaling_level)
                    .is_some_and(|(n, alvo)| n >= alvo)
            })
        {
            self.spike_inimigo = true;
            let mut evento = Evento::grupo("mental", "mental.enemy_spike.1", c.tempo, 12.0);
            // O fragmento fala em minutos; o nível não entra como medida de tempo.
            evento.detalhe = Detalhe::PicoInimigo {
                campeao: inimigo.nome_campeao().into(),
                minutos: (c.tempo / 60.0).floor() as u32,
            };
            saida.push(evento);
        } else if !self.spike_inimigo_logo
            && inimigos().any(|i| perto(i.level, c.metadados.obter(i).scaling_level))
        {
            self.spike_inimigo_logo = true;
            emitir(saida, "mental.enemy_spike_soon_clips", None, c.tempo, 12.0);
        }
    }

    fn periodico(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>) {
        let ultimo = *self.ultimo_periodico.get_or_insert(c.tempo);
        if c.tempo - ultimo < 240.0 {
            return;
        }
        let (Some(rota), Some(meu)) = (c.rota, equipe(&c.local.team)) else {
            return;
        };
        let mut kills = [0_i64; 2];
        let mut tem_equipe = [false; 2];
        for jogador in &c.snap.all_players {
            let (Some(time), Some(k)) = (equipe(&jogador.team), jogador.scores.kills) else {
                return;
            };
            kills[time] += i64::from(k);
            tem_equipe[time] = true;
        }
        if !tem_equipe.into_iter().all(|tem| tem) {
            return;
        }
        self.ultimo_periodico = Some(c.tempo);
        let suporte = rota == Rota::Suporte;
        // Escolha do VEXAR: saldo de três abates define vantagem; o cálculo original é parcial.
        let saldo = kills[meu] - kills[1 - meu];
        let (chave, variantes): (&str, Option<&'static [u8]>) = match (c.tempo, saldo, suporte) {
            (1500.0.., 3.., _) => ("mental.late_winning", None),
            (1500.0.., ..=-3, true) => ("mental.late_losing_support", None),
            (1500.0.., ..=-3, false) => ("mental.late_losing", None),
            (1500.0.., _, _) => ("mental.late_close", None),
            (..600.0, 3.., true) => ("mental.pick_winning", Some(&[1, 3])),
            (..600.0, 3.., false) => ("mental.pick_winning", Some(&[2, 3])),
            (_, 3.., _) => ("mental.pick_winning", Some(&[4, 5, 6, 7, 8])),
            (..600.0, ..=-3, true) => ("mental.pick_losing", Some(&[1, 3, 4])),
            (..600.0, ..=-3, false) => ("mental.pick_losing", Some(&[2, 8, 9])),
            (_, ..=-3, true) => ("mental.pick_losing", Some(&[3, 4, 5, 6])),
            (_, ..=-3, false) => ("mental.pick_losing", Some(&[8, 9, 10, 11])),
            (..600.0, _, true) => ("mental.pick_close", Some(&[1, 2, 3, 4, 5, 6])),
            (..600.0, _, false) => ("mental.pick_close", Some(&[7, 8, 9, 10, 11, 12])),
            _ => ("mental.pick_close", Some(&[14, 15, 16, 17, 18])),
        };
        emitir(saida, chave, variantes, c.tempo, 12.0);
    }
}

fn perto(nivel: Option<u32>, escala: Option<u32>) -> bool {
    nivel
        .zip(escala)
        .is_some_and(|(n, e)| n.checked_add(1) == Some(e))
}

fn emitir(
    saida: &mut Vec<Evento>,
    chave: &str,
    variantes: Option<&'static [u8]>,
    tempo: f64,
    validade: f64,
) {
    let mut evento = Evento::grupo("mental", chave, tempo, validade);
    if let Some(numeros) = variantes {
        evento.selecao = Some(Selecao::Variantes {
            grupo: chave.into(),
            numeros,
        });
    }
    saida.push(evento);
}

#[derive(Default)]
struct Vantagem {
    anterior: Option<[usize; 2]>,
    mortes: VecDeque<(f64, [usize; 2])>,
    ultimo: Option<f64>,
    travado: bool,
}

impl Vantagem {
    fn avaliar(&mut self, c: &Contexto<'_>, vivo: bool, saida: &mut Vec<Evento>) {
        let Some(meu) = equipe(&c.local.team) else {
            return;
        };
        let mut atuais = [0_usize; 2];
        let mut equipes = [false; 2];
        for jogador in &c.snap.all_players {
            let (Some(time), Some(morto)) = (equipe(&jogador.team), jogador.is_dead) else {
                self.anterior = None;
                return;
            };
            equipes[time] = true;
            atuais[time] += usize::from(morto);
        }
        if !equipes.into_iter().all(|tem| tem) {
            return;
        }
        if let Some(anterior) = self.anterior.replace(atuais) {
            let aumentos = [
                atuais[0].saturating_sub(anterior[0]),
                atuais[1].saturating_sub(anterior[1]),
            ];
            if aumentos != [0, 0] {
                self.mortes.push_back((c.tempo, aumentos));
            }
        }
        while self.mortes.front().is_some_and(|(t, _)| c.tempo - t > 15.0) {
            self.mortes.pop_front();
        }
        let (aliados, inimigos) = self.mortes.iter().fold((0, 0), |(a, i), (_, mortes)| {
            (a + mortes[meu], i + mortes[1 - meu])
        });
        if inimigos < 3 || inimigos <= aliados {
            self.travado = false;
        } else if vivo && !self.travado && self.ultimo.is_none_or(|t| c.tempo - t >= 5.0) {
            self.travado = true;
            self.ultimo = Some(c.tempo);
            let chave = match inimigos {
                3 => "mental.advantage_clips.1",
                4 => "mental.advantage_clips.2",
                _ => "mental.ace_clips",
            };
            emitir(saida, chave, None, c.tempo, 8.0);
        }
    }
}

#[derive(Default)]
struct Troca {
    base: Option<(f64, f64)>,
    espera: Option<(f64, u32)>,
    falas: u8,
}

impl Troca {
    fn avaliar(&mut self, c: &Contexto<'_>, vida: Option<f64>, saida: &mut Vec<Evento>) {
        if c.tempo > 300.0 || self.falas >= 2 || !c.rota.is_some_and(|r| r != Rota::Selva) {
            return;
        }
        let (Some(vida), Some(mortes)) = (vida, c.local.scores.deaths) else {
            self.base = None;
            self.espera = None;
            return;
        };
        if c.local.is_dead != Some(false) {
            self.base = None;
            self.espera = None;
            return;
        }
        if let Some((inicio, antes)) = self.espera {
            if mortes > antes {
                self.espera = None;
            } else if c.tempo - inicio >= 4.0 {
                self.espera = None;
                self.falas += 1;
                emitir(saida, "mental.early_trade_praise", None, c.tempo, 8.0);
            }
        }
        if self.base.is_some_and(|(t, anterior)| {
            c.tempo - t <= 3.0 && anterior >= 0.85 && anterior - vida + f64::EPSILON >= 0.15
        }) && self.espera.is_none()
            && !c.base
        {
            self.espera = Some((c.tempo, mortes));
            self.base = Some((c.tempo, vida));
        } else if self
            .base
            .is_none_or(|(t, anterior)| c.tempo - t > 3.0 || vida > anterior)
        {
            self.base = Some((c.tempo, vida));
        }
    }
}
