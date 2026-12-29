use super::{Evento, Janela, Selecao, cruzou};
use crate::dados::{Jogador, Registro, Snapshot};

const JANELA_MULTI: f64 = 10.0;
const JANELA_TROCA: f64 = 5.0;
const JANELA_MORTES: f64 = 180.0;

pub(super) fn avaliar(
    saida: &mut Vec<Evento>,
    atual: &Snapshot,
    eu: &Jogador,
    previo: Option<&Jogador>,
    historico: &[&Registro],
    novos: &[&Registro],
    j: Janela,
) {
    let meu_nome = |nome: &str| atual.e_jogador(nome, eu);
    let abates: Vec<_> = historico
        .iter()
        .copied()
        .filter(|r| r.nome == "ChampionKill" && meu_nome(&r.killer_name))
        .collect();
    let mortes: Vec<_> = historico
        .iter()
        .copied()
        .filter(|r| r.nome == "ChampionKill" && meu_nome(&r.victim_name))
        .collect();
    let multikills: Vec<_> = historico
        .iter()
        .copied()
        .filter(|r| r.nome == "Multikill" && meu_nome(&r.killer_name))
        .collect();
    let tempo = |r: &Registro| r.tempo.unwrap_or_default();
    let primeiro = abates.first().copied();
    let first_blood = historico.iter().find(|r| r.nome == "FirstBlood");
    let houve_troca = |abate: f64| {
        mortes.iter().any(|morte| {
            let t = tempo(morte);
            (abate - t).abs() <= JANELA_TROCA
                && (1..=2).contains(
                    &abates
                        .iter()
                        .filter(|r| (tempo(r) - t).abs() <= JANELA_TROCA)
                        .count(),
                )
        })
    };

    for grupo in abates.chunk_by(|a, b| tempo(b) - tempo(a) <= JANELA_MULTI) {
        let (Some(&inicio), Some(&fim)) = (grupo.first(), grupo.last()) else {
            continue;
        };
        let (inicio, fim) = (tempo(inicio), tempo(fim));
        let vence = fim + JANELA_MULTI;
        // Aguardar a janela de multikill evita falar "single" antes do segundo abate.
        if inicio <= j.inicio || !cruzou(j.antes, j.agora, vence) {
            continue;
        }
        let quantidade = multikills
            .iter()
            .filter(|r| tempo(r) >= inicio && tempo(r) <= fim + 1.0)
            .map(|r| r.kill_streak)
            .max()
            .unwrap_or(1);
        let foi_primeiro = primeiro.is_some_and(|r| tempo(r) == inicio);
        let chave = match quantidade {
            5.. => "kill.penta_kill",
            4 => "kill.quadra_clips",
            3 => "kill.triple_kill",
            2 => "kill.double_kill",
            _ if grupo.len() > 1 || houve_troca(inicio) => continue,
            _ if grupo.iter().any(|r| r.shutdown == Some(true)) => "kill.shutdown",
            _ if j.nivel2 == Some(inicio) => "kill.level2_kill",
            _ if foi_primeiro => "kill.first_kill",
            _ => "kill.single_kill",
        };
        let mut evento = Evento::grupo("kill", chave, vence, 10.0);
        if chave == "kill.first_kill" && !first_blood.is_some_and(|r| meu_nome(&r.recipient)) {
            evento.selecao = Some(Selecao::Variantes {
                grupo: chave.into(),
                numeros: &[1, 2],
            });
        }
        saida.push(evento);
    }

    // O relatório de multikill pode chegar sem o ChampionKill no mesmo snapshot.
    for &r in novos
        .iter()
        .filter(|r| r.nome == "Multikill" && meu_nome(&r.killer_name))
    {
        if abates.iter().any(|a| (tempo(a) - tempo(r)).abs() <= 1.0) {
            continue;
        }
        let chave = match r.kill_streak {
            2 => "kill.double_kill",
            3 => "kill.triple_kill",
            4 => "kill.quadra_clips",
            5.. => "kill.penta_kill",
            _ => continue,
        };
        saida.push(Evento::grupo("kill", chave, tempo(r), 10.0));
    }

    if let (Some(antes), Some(agora)) = (previo.and_then(|p| p.scores.kills), eu.scores.kills) {
        for (marco, chave) in [
            (5, "kill.kill_5"),
            (10, "kill.kill_10"),
            (15, "kill.kill_15"),
            (20, "kill.kill_20"),
        ] {
            if antes < marco && agora >= marco {
                saida.push(Evento::grupo("kill", chave, j.agora, 18.0));
            }
        }
    }

    for morte in &mortes {
        let t = tempo(morte);
        if t <= j.inicio {
            continue;
        }
        if cruzou(j.antes, j.agora, t + JANELA_TROCA)
            && !multikills
                .iter()
                .any(|r| r.kill_streak >= 2 && (tempo(r) - t).abs() <= JANELA_TROCA + 1.0)
        {
            let quantidade = abates
                .iter()
                .filter(|r| (tempo(r) - t).abs() <= JANELA_TROCA)
                .count();
            let chave = match quantidade {
                1 => "kill.trade_1",
                2 => "kill.trade_2",
                _ => continue,
            };
            saida.push(Evento::grupo("kill", chave, t + JANELA_TROCA, 10.0));
        }
    }
    if let Some(&morte) = mortes.last()
        && novos.iter().any(|r| std::ptr::eq(*r, morte))
    {
        let t = tempo(morte);
        let seguidas = mortes
            .iter()
            .rev()
            .take_while(|r| {
                t - tempo(r) <= JANELA_MORTES
                    && !abates.iter().any(|a| tempo(a) > tempo(r) && tempo(a) <= t)
            })
            .count();
        if seguidas == 3 {
            saida.push(Evento::grupo("kill", "kill.streak", t, 12.0));
        }
    }
}

#[derive(Default)]
pub(super) struct Combate {
    assists: u32,
    bounty: bool,
    avisados: std::collections::HashSet<String>,
    nemesis: std::collections::HashMap<String, usize>,
    cs: bool,
    perfeito: bool,
    dominante: bool,
    nivel2: Option<f64>,
    nivel2_emitido: bool,
}

impl Combate {
    pub(super) fn armar(&mut self, snap: &Snapshot, eu: &Jogador, historico: &[&Registro]) {
        let mut mudos = Vec::new();
        self.placar(snap, eu, &mut mudos);
        self.dominante |= eu
            .scores
            .kills
            .zip(eu.scores.deaths)
            .is_some_and(|(k, d)| k >= 7 && d <= 1);
        for &r in historico {
            self.registrar(snap, eu, r, &mut mudos);
        }
    }

    pub(super) fn nivel2(
        &mut self,
        snap: &Snapshot,
        eu: &Jogador,
        novos: &[&Registro],
    ) -> Option<f64> {
        if !self.nivel2_emitido
            && snap.active_player.level == Some(2)
            && let Some(r) = novos.iter().find(|r| {
                r.nome == "ChampionKill"
                    && snap.e_jogador(&r.killer_name, eu)
                    && snap.inimigos(eu).any(|j| {
                        snap.e_jogador(&r.victim_name, j) && j.level.is_some_and(|n| n <= 1)
                    })
            })
        {
            self.nivel2 = r.tempo;
        }
        (!self.nivel2_emitido).then_some(self.nivel2).flatten()
    }

    pub(super) fn avaliar(
        &mut self,
        snap: &Snapshot,
        novos: &[&Registro],
        saida: &mut Vec<Evento>,
        marco: usize,
    ) {
        self.nivel2_emitido |= saida
            .iter()
            .skip(marco)
            .any(|e| e.chave() == Some("kill.level2_kill"));
        let Some(eu) = snap.jogador() else {
            return;
        };
        for &r in novos {
            self.registrar(snap, eu, r, saida);
        }
        self.placar(snap, eu, saida);
    }

    fn registrar(&mut self, snap: &Snapshot, eu: &Jogador, r: &Registro, saida: &mut Vec<Evento>) {
        if r.nome != "ChampionKill" {
            return;
        }
        let Some(t) = r.tempo else {
            return;
        };
        if eu.rota() == Some(crate::dados::Rota::Suporte)
            && !snap.e_jogador(&r.killer_name, eu)
            && r.assisters.iter().any(|nome| snap.e_jogador(nome, eu))
        {
            self.assists = self.assists.saturating_add(1);
            let chave = match self.assists {
                5 => "kill.sup_multi_assist.5",
                10 => "kill.sup_multi_assist.10",
                15 => "kill.sup_multi_assist.15",
                20 => "kill.sup_multi_assist.20",
                _ => "kill.assists",
            };
            saida.push(Evento::grupo("kill", chave, t, 6.0));
        }
        if snap.e_jogador(&r.victim_name, eu)
            && let Some(id) = snap
                .inimigos(eu)
                .find(|i| snap.e_jogador(&r.killer_name, i))
                .and_then(Jogador::identificador)
        {
            let contador = self.nemesis.entry(id).or_default();
            *contador = contador.saturating_add(1);
            // Somente a transição comprovada; a reemissão original ainda é desconhecida.
            if *contador == 3 {
                saida.push(Evento::grupo("kill", "kill.nemesis", t, 6.0));
            }
        }
    }

    fn placar(&mut self, snap: &Snapshot, eu: &Jogador, saida: &mut Vec<Evento>) {
        let Some(t) = snap.tempo() else {
            return;
        };
        if let (Some(k), Some(d)) = (eu.scores.kills, eu.scores.deaths) {
            if k >= 5 && d <= 1 && !self.bounty {
                self.bounty = true;
                saida.push(Evento::grupo("kill", "kill.bounty_alert", t, 6.0));
            }
            if k >= 3 && d == 0 && !self.perfeito {
                self.perfeito = true;
                saida.push(Evento::grupo("kill", "kill.kda_perfect", t, 6.0));
            } else if k >= 7 && d <= 1 && !self.dominante {
                self.dominante = true;
                saida.push(Evento::grupo("kill", "kill.kda_dominating", t, 6.0));
            }
        }
        if t <= 1500.0 {
            for inimigo in snap.inimigos(eu) {
                if inimigo
                    .scores
                    .kills
                    .zip(inimigo.scores.deaths)
                    .is_some_and(|(k, d)| k >= 6 && k.saturating_sub(d) >= 4)
                    && let Some(id) = inimigo.identificador()
                    && self.avisados.insert(id)
                {
                    saida.push(Evento::grupo("kill", "kill.enemy_fed", t, 6.0));
                }
            }
        }
        if !self.cs
            && (420.0..=1000.0).contains(&t)
            && let Some((a, b)) = eu
                .scores
                .creep_score
                .zip(snap.oponente(eu).and_then(|i| i.scores.creep_score))
            && a.abs_diff(b) > 24
        {
            self.cs = true;
            let chave = if a > b {
                "kill.cs_lead"
            } else {
                "kill.cs_behind"
            };
            saida.push(Evento::grupo("kill", chave, t, 6.0));
        }
    }
}
