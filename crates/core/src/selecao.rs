use crate::{
    dados::{Campeao, Rota, normalizar},
    eventos::{Detalhe, Evento, Fragmento},
    lcu::{Acao, Fase, LeituraLcu, Membro, Sessao},
    metadados::Metadados,
};
use std::collections::{BTreeMap, HashSet};

pub(crate) const CATEGORIA: &str = "champ_select";

pub(crate) fn fala_de_turno(evento: &Evento) -> bool {
    evento.categoria == CATEGORIA
        && matches!(
            evento.chave(),
            Some("champ_select.pick" | "champ_select.pick_hint" | "champ_select.counter_pick")
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tipo {
    Pick,
    Ban,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Turno {
    id: u32,
    tipo: Tipo,
}

#[derive(Default)]
pub(crate) struct SelecaoLocal {
    fase: Option<Fase>,
    avisos: HashSet<&'static str>,
    jogo: Option<u64>,
    etapa: Option<String>,
    viu_sessao: bool,
    observou_integral: bool,
    turno: Option<Turno>,
    turno_fresco: bool,
    rota: Option<Rota>,
    oponente: Option<u32>,
}

#[derive(Default)]
pub(crate) struct Atualizacao {
    pub limpar: bool,
    pub invalidar_turno: bool,
    pub eventos: Vec<Evento>,
}

impl SelecaoLocal {
    pub fn avaliar(
        &mut self,
        leitura: LeituraLcu,
        meta: &Metadados,
        campeoes: &[Campeao],
        tempo: f64,
    ) -> Atualizacao {
        let mut saida = Atualizacao::default();
        if !leitura.aberto {
            saida.limpar = self.fase.is_some();
            *self = Self::default();
            return saida;
        }
        let Some(fase) = leitura.fase else {
            saida.limpar = matches!(self.fase, Some(Fase::ReadyCheck | Fase::ChampSelect));
            saida.invalidar_turno = self.turno.is_some();
            return saida;
        };
        let anterior = self.fase.replace(fase);
        if !matches!(fase, Fase::ReadyCheck | Fase::ChampSelect) {
            saida.limpar =
                anterior.is_some_and(|f| matches!(f, Fase::ReadyCheck | Fase::ChampSelect));
            *self = Self {
                fase: Some(fase),
                ..Self::default()
            };
            return saida;
        }

        if fase == Fase::ReadyCheck {
            if anterior == Some(Fase::ChampSelect) {
                saida.limpar = true;
                *self = Self {
                    fase: Some(fase),
                    observou_integral: true,
                    ..Self::default()
                };
            }
            self.observou_integral |= anterior.is_some_and(inicio_observavel);
            if self.avisos.insert("found") && self.observou_integral {
                saida
                    .eventos
                    .push(Evento::grupo(CATEGORIA, "champ_select.found", tempo, 20.0));
            }
            self.observou_integral = true;
            return saida;
        }

        self.observou_integral |= anterior.is_some_and(inicio_observavel);
        let Some(sessao) = leitura.sessao else {
            // Um 404 transitório não constitui uma nova sessão.
            saida.limpar = true;
            saida.invalidar_turno = self.turno.is_some();
            return saida;
        };
        let avancou = sessao.game_id.filter(|&id| id > 0);
        let etapa = sessao.timer.phase.to_ascii_uppercase();
        let voltou = self.etapa.as_deref().is_some_and(|antes| {
            matches!(
                (antes, etapa.as_str()),
                ("BAN_PICK" | "FINALIZATION", "PLANNING") | ("FINALIZATION", "BAN_PICK")
            )
        });
        if self.jogo.zip(avancou).is_some_and(|(a, b)| a != b) || voltou {
            saida.limpar = true;
            *self = Self {
                fase: Some(fase),
                observou_integral: true,
                ..Self::default()
            };
        }
        self.jogo = avancou.or(self.jogo);
        self.etapa = Some(etapa);
        let base = !self.viu_sessao && !self.observou_integral;
        self.viu_sessao = true;

        let rota = membro_local(&sessao).and_then(|m| Rota::de(&m.assigned_position));
        if self.avisos.insert("found") {
            let anuncio = rota.map_or_else(
                || Evento::grupo(CATEGORIA, "champ_select.found", tempo, 20.0),
                |r| {
                    frase(
                        "champ_select.found_with_position",
                        tempo,
                        20.0,
                        vec![],
                        vec![Fragmento::Chave(clipe_rota(r))],
                    )
                },
            );
            saida.eventos.push(anuncio);
        } else if let Some(r) = rota
            && self.rota != Some(r)
        {
            saida.eventos.push(frase(
                "champ_select.playing_as",
                tempo,
                20.0,
                vec![],
                vec![Fragmento::Chave(clipe_rota(r))],
            ));
        }
        self.rota = rota;

        let atual = turno(&sessao);
        let mudou_turno = atual != self.turno;
        saida.invalidar_turno = mudou_turno;
        if mudou_turno {
            self.turno = atual;
            self.turno_fresco = !base && atual.is_some();
        }
        let trancados = trancados(&sessao);
        let aliados = time(&sessao.my_team, &trancados);
        let inimigos = time(&sessao.their_team, &trancados);
        self.composicao(
            &aliados,
            &inimigos,
            meta,
            campeoes,
            tempo,
            &mut saida.eventos,
        );

        let alvo = rota.and_then(|r| adversario(r, &inimigos, meta, campeoes));
        if let Some(alvo) = alvo
            && self.oponente != alvo.id
        {
            self.oponente = alvo.id;
            saida.eventos.push(frase(
                "champ_select.enemy_picked",
                tempo,
                20.0,
                vec![],
                vec![
                    nome(alvo),
                    Fragmento::Chave("champ_select.probable_opponent"),
                ],
            ));
        }
        if let Some(alvo) = alvo
            && sessao
                .local_player_cell_id
                .is_some_and(|cell| trancados.contains_key(&cell))
            && self.avisos.insert("matchup")
        {
            saida.eventos.push(frase(
                "champ_select.matchup_tip_intro",
                tempo,
                20.0,
                vec![],
                vec![Fragmento::DicaInimigo(alvo.key.clone())],
            ));
        }

        if atual.is_some_and(|a| a.tipo == Tipo::Pick) && self.turno_fresco {
            let validade = sessao
                .timer
                .adjusted_time_left_in_phase
                .filter(|t| t.is_finite())
                .map_or(20.0, |t| (t / 1000.0).clamp(0.0, 20.0));
            let validade = if sessao.timer.is_infinite {
                20.0
            } else {
                validade
            };
            if validade > 0.0 {
                let sugestoes = rota
                    .zip(alvo)
                    .map(|(r, alvo)| counters(r, alvo, &sessao, &trancados, meta, campeoes))
                    .unwrap_or_default();
                if mudou_turno {
                    // A troca de ordem só é sugerida quando existe outro pick aliado pendente.
                    let dica = sugestoes.is_empty() && pode_trocar_ordem(&sessao);
                    saida.eventos.push(Evento::grupo(
                        CATEGORIA,
                        if dica {
                            "champ_select.pick_hint"
                        } else {
                            "champ_select.pick"
                        },
                        tempo,
                        validade,
                    ));
                }
                if let Some(primeiro) = sugestoes.first().copied()
                    && self.avisos.insert("counter")
                {
                    let mut depois = vec![nome(primeiro)];
                    if let Some(alt) = sugestoes.get(1).copied() {
                        depois.extend([Fragmento::Chave("champ_select.counter_alt"), nome(alt)]);
                    }
                    saida.eventos.push(frase(
                        "champ_select.counter_pick",
                        tempo,
                        validade,
                        vec![],
                        depois,
                    ));
                }
            }
        }
        // Ambos os áudios de ban disponíveis exigem um campeão específico.
        if base {
            saida.eventos.clear();
        }
        saida
    }

    fn composicao(
        &mut self,
        aliados: &[(u32, Option<Rota>)],
        inimigos: &[(u32, Option<Rota>)],
        meta: &Metadados,
        campeoes: &[Campeao],
        tempo: f64,
        eventos: &mut Vec<Evento>,
    ) {
        let dados = |id| por_id(campeoes, id).and_then(|c| meta.draft(c));
        // Heurísticas do VEXAR: quatro aliados já travados com o mesmo dano e
        // contagens positivas de ameaças conhecidas nos campeões inimigos travados.
        if aliados.len() >= 4 {
            for (dano, chave) in [
                ("AP", "champ_select.team_needs_ad"),
                ("AD", "champ_select.team_needs_ap"),
            ] {
                if aliados
                    .iter()
                    .all(|(id, _)| dados(*id).is_some_and(|m| m.damage.eq_ignore_ascii_case(dano)))
                    && self.avisos.insert(chave)
                {
                    eventos.push(Evento::grupo(CATEGORIA, chave, tempo, 60.0));
                }
            }
        }
        if inimigos.len() >= 3 {
            let (mut tanques, mut assassinos, mut controle) = (0, 0, 0);
            for m in inimigos.iter().filter_map(|(id, _)| dados(*id)) {
                tanques +=
                    usize::from(m.tag("TANK_HEAVY") || m.damage.eq_ignore_ascii_case("TANK"));
                assassinos += usize::from(m.tag("ASSASSIN"));
                controle += usize::from(m.tag("CC_HEAVY"));
            }
            for (condicao, chave) in [
                (tanques >= 2, "champ_select.enemy_tank_heavy"),
                (assassinos >= 2, "champ_select.enemy_assassin_heavy"),
                (controle >= 3, "champ_select.cleanse_generic"),
            ] {
                if condicao && self.avisos.insert(chave) {
                    eventos.push(Evento::grupo(CATEGORIA, chave, tempo, 60.0));
                }
            }
        }
    }
}

fn inicio_observavel(fase: Fase) -> bool {
    matches!(fase, Fase::None | Fase::Lobby | Fase::Matchmaking)
}

fn clipe_rota(rota: Rota) -> &'static str {
    match rota {
        Rota::Topo => "lane.top",
        Rota::Selva => "lane.jungle",
        Rota::Meio => "lane.mid",
        Rota::Atirador => "lane.adc",
        Rota::Suporte => "lane.support",
    }
}

fn membro_local(sessao: &Sessao) -> Option<&Membro> {
    unico(
        sessao
            .my_team
            .iter()
            .filter(|m| m.cell_id.is_some() && m.cell_id == sessao.local_player_cell_id),
    )
}

fn turno(sessao: &Sessao) -> Option<Turno> {
    let local = sessao.local_player_cell_id?;
    if matches!(sessao.timer.phase.as_str(), "PLANNING" | "FINALIZATION") {
        return None;
    }
    unico(
        sessao
            .actions
            .iter()
            .flatten()
            .filter(|a| a.actor_cell_id == Some(local) && a.is_in_progress && !a.completed),
    )
    .and_then(|a| {
        Some(Turno {
            id: a.id?,
            tipo: match a.tipo.as_str() {
                "pick" => Tipo::Pick,
                "ban" => Tipo::Ban,
                _ => return None,
            },
        })
    })
}

fn pode_trocar_ordem(sessao: &Sessao) -> bool {
    let local = sessao.local_player_cell_id;
    sessao.actions.iter().flatten().any(|a| {
        a.tipo == "pick"
            && !a.completed
            && !a.is_in_progress
            && a.actor_cell_id.is_some()
            && a.actor_cell_id != local
            && sessao.my_team.iter().any(|m| m.cell_id == a.actor_cell_id)
    })
}

fn trancados(sessao: &Sessao) -> BTreeMap<u32, u32> {
    let mut picks: BTreeMap<_, _> = sessao
        .actions
        .iter()
        .flatten()
        .filter(|a| a.completed && a.tipo == "pick")
        .filter_map(|a| Some((a.actor_cell_id?, a.champion_id.filter(|&id| id > 0)?)))
        .collect();
    if sessao.timer.phase.eq_ignore_ascii_case("FINALIZATION") {
        picks.extend(
            sessao
                .my_team
                .iter()
                .chain(&sessao.their_team)
                .filter_map(|m| Some((m.cell_id?, m.champion_id.filter(|&id| id > 0)?))),
        );
    }
    picks
}

fn time(membros: &[Membro], trancados: &BTreeMap<u32, u32>) -> Vec<(u32, Option<Rota>)> {
    let mut vistos = HashSet::new();
    membros
        .iter()
        .filter_map(|m| {
            let id = *trancados.get(&m.cell_id?)?;
            vistos
                .insert(id)
                .then(|| (id, Rota::de(&m.assigned_position)))
        })
        .collect()
}

fn por_id(campeoes: &[Campeao], id: u32) -> Option<&Campeao> {
    campeoes.iter().find(|c| c.id == Some(id))
}

fn adversario<'a>(
    rota: Rota,
    inimigos: &[(u32, Option<Rota>)],
    meta: &Metadados,
    campeoes: &'a [Campeao],
) -> Option<&'a Campeao> {
    let mut declarados = inimigos.iter().filter(|(_, r)| *r == Some(rota));
    if let Some((id, _)) = declarados.next() {
        return declarados
            .next()
            .is_none()
            .then(|| por_id(campeoes, *id))
            .flatten();
    }
    // Sem posição explícita, exigimos os cinco picks e uma única rota compatível.
    if inimigos.len() != 5 {
        return None;
    }
    let mut candidatos = Vec::new();
    for &(id, posicao) in inimigos {
        if posicao.is_some() {
            continue;
        }
        let c = por_id(campeoes, id)?;
        let dados = meta.draft(c)?;
        if dados.lanes.is_empty() {
            return None;
        }
        if dados.lanes.iter().any(|r| Rota::de(r) == Some(rota)) {
            candidatos.push(c);
        }
    }
    unico(candidatos.into_iter())
}

fn counters<'a>(
    rota: Rota,
    alvo: &Campeao,
    sessao: &Sessao,
    trancados: &BTreeMap<u32, u32>,
    meta: &Metadados,
    campeoes: &'a [Campeao],
) -> Vec<&'a Campeao> {
    let Some(dados) = meta.draft(alvo) else {
        return Vec::new();
    };
    let mut ocupados: HashSet<u32> = trancados
        .values()
        .copied()
        .chain(
            sessao
                .bans
                .my_team_bans
                .iter()
                .chain(&sessao.bans.their_team_bans)
                .filter_map(|&id| u32::try_from(id).ok()),
        )
        .chain(
            sessao
                .actions
                .iter()
                .flatten()
                .filter(|a: &&Acao| a.tipo == "ban" && a.completed)
                .filter_map(|a| a.champion_id),
        )
        .collect();
    dados
        .counters
        .iter()
        .filter_map(|slug| {
            let slug = normalizar(slug);
            let candidato = campeoes.iter().find(|c| c.corresponde(&slug))?;
            let id = candidato.id?;
            let rotas = &meta.draft(candidato)?.lanes;
            (id > 0 && rotas.iter().any(|pos| Rota::de(pos) == Some(rota)) && ocupados.insert(id))
                .then_some(candidato)
        })
        .take(2)
        .collect()
}

fn unico<T>(mut itens: impl Iterator<Item = T>) -> Option<T> {
    let primeiro = itens.next()?;
    itens.next().is_none().then_some(primeiro)
}

fn nome(campeao: &Campeao) -> Fragmento {
    Fragmento::Campeao(campeao.name_pt.clone())
}

fn frase(
    chave: &str,
    tempo: f64,
    validade: f64,
    antes: Vec<Fragmento>,
    depois: Vec<Fragmento>,
) -> Evento {
    let mut evento = Evento::grupo(CATEGORIA, chave, tempo, validade);
    evento.detalhe = Detalhe::Composto { antes, depois };
    evento
}

#[cfg(test)]
mod testes {
    use super::*;
    use serde_json::json;

    fn leitura(fase: Fase, sessao: Option<Sessao>) -> LeituraLcu {
        LeituraLcu {
            aberto: true,
            fase: Some(fase),
            sessao,
        }
    }

    fn sessao(jogo: u64, rota: &str, tipo: &str) -> Sessao {
        serde_json::from_value(json!({
            "gameId": jogo, "localPlayerCellId": 0,
            "myTeam": [{"cellId":0,"assignedPosition":rota}],
            "actions": [[{"id":7,"actorCellId":0,"type":tipo,"isInProgress":true}]],
            "timer":{"phase":"BAN_PICK", "adjustedTimeLeftInPhase":9000}
        }))
        .unwrap()
    }

    fn chaves(a: &Atualizacao) -> Vec<&str> {
        a.eventos.iter().filter_map(Evento::chave).collect()
    }

    #[test]
    fn found_rota_pick_ban_silencioso_e_dodge() {
        let mut motor = SelecaoLocal::default();
        let meta = Metadados::default();
        let mut ver = |d| motor.avaliar(d, &meta, &[], 0.0);
        assert!(chaves(&ver(leitura(Fase::Matchmaking, None))).is_empty());
        let ban = ver(leitura(Fase::ChampSelect, Some(sessao(1, "bottom", "ban"))));
        assert_eq!(chaves(&ban), ["champ_select.found_with_position"]);
        assert_eq!(
            ban.eventos[0].detalhe,
            Detalhe::Composto {
                antes: vec![],
                depois: vec![Fragmento::Chave("lane.adc")],
            }
        );
        let pick = ver(leitura(
            Fase::ChampSelect,
            Some(sessao(1, "bottom", "pick")),
        ));
        assert!(pick.invalidar_turno);
        assert_eq!(chaves(&pick), ["champ_select.pick"]);
        assert_eq!(pick.eventos[0].ate, 9.0);
        assert!(
            chaves(&ver(leitura(
                Fase::ChampSelect,
                Some(sessao(1, "bottom", "pick"))
            )))
            .is_empty()
        );
        assert!(ver(leitura(Fase::Matchmaking, None)).limpar);
        assert_eq!(
            chaves(&ver(leitura(Fase::ReadyCheck, None))),
            ["champ_select.found"]
        );
        assert_eq!(
            chaves(&ver(leitura(
                Fase::ChampSelect,
                Some(sessao(2, "top", "ban"))
            ))),
            ["champ_select.playing_as"]
        );
        assert!(ver(leitura(Fase::InProgress, None)).limpar);
    }

    #[test]
    fn abre_no_meio_sem_retrospecto_e_404_nao_rearma_turno() {
        let mut motor = SelecaoLocal::default();
        let meta = Metadados::default();
        let mut ver = |d| motor.avaliar(d, &meta, &[], 0.0);
        let mut atual = sessao(1, "top", "pick");
        assert!(chaves(&ver(leitura(Fase::ChampSelect, Some(atual.clone())))).is_empty());
        assert!(ver(leitura(Fase::ChampSelect, None)).invalidar_turno);
        assert!(chaves(&ver(leitura(Fase::ChampSelect, Some(atual.clone())))).is_empty());
        atual.actions[0][0].id = Some(8);
        assert_eq!(
            chaves(&ver(leitura(Fase::ChampSelect, Some(atual)))),
            ["champ_select.pick"]
        );
        let nova = ver(leitura(Fase::ChampSelect, Some(sessao(2, "", "ban"))));
        assert!(nova.limpar);
        assert_eq!(chaves(&nova), ["champ_select.found"]);
        assert!(chaves(&ver(leitura(Fase::ChampSelect, None))).is_empty());
    }

    fn catalogo() -> Vec<Campeao> {
        (1..=12)
            .map(|id| Campeao {
                id: Some(id),
                key: format!("Voz{id}"),
                canonical: format!("voz{id}"),
                name_en: format!("Voz{id}"),
                name_pt: format!("Voz{id}"),
            })
            .collect()
    }

    #[test]
    fn composicao_e_counters_usam_picks_completos_e_dados_locais() {
        use std::fs;
        let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        fs::write(pasta.path().join("champion-metadata.json"), r#"{
            "voz2":{"damage":"AP"}, "voz3":{"damage":"AP"}, "voz4":{"damage":"AP"}, "voz5":{"damage":"AP"},
            "voz6":{"damage":"TANK","tags":["CC_HEAVY"],"lanes":["TOP"],"counters":["voz9","voz10","voz11","voz12"]},
            "voz7":{"damage":"TANK","tags":["ASSASSIN","CC_HEAVY"]},
            "voz8":{"damage":"AD","tags":["ASSASSIN","CC_HEAVY"]},
            "voz9":{"lanes":["TOP"]}, "voz10":{"lanes":["MIDDLE"]},
            "voz11":{"lanes":["TOP"]}, "voz12":{"lanes":["TOP"]}
        }"#).unwrap();
        let catalogo = catalogo();
        let meta = Metadados::carregar(pasta.path(), &catalogo).unwrap();
        let mut motor = SelecaoLocal::default();
        motor.avaliar(leitura(Fase::Lobby, None), &meta, &catalogo, 0.0);
        let mut s = sessao(1, "top", "pick");
        s.bans.my_team_bans.push(9);
        for id in 2..=8 {
            let membro = Membro {
                cell_id: Some(id),
                champion_id: Some(id),
                assigned_position: if id == 6 { "top".into() } else { String::new() },
            };
            if id <= 5 {
                s.my_team.push(membro);
            } else {
                s.their_team.push(membro);
            }
            s.actions[0].push(Acao {
                id: Some(20 + id),
                actor_cell_id: Some(id),
                champion_id: Some(id),
                completed: id != 5,
                is_in_progress: false,
                tipo: "pick".into(),
            });
        }
        let a = motor.avaliar(
            leitura(Fase::ChampSelect, Some(s.clone())),
            &meta,
            &catalogo,
            0.0,
        );
        let ch = chaves(&a);
        assert!(!ch.contains(&"champ_select.team_needs_ad"));
        for chave in [
            "champ_select.enemy_tank_heavy",
            "champ_select.enemy_assassin_heavy",
            "champ_select.cleanse_generic",
            "champ_select.enemy_picked",
            "champ_select.counter_pick",
        ] {
            assert!(ch.contains(&chave), "{chave}");
        }
        let counter = a
            .eventos
            .iter()
            .find(|e| e.chave() == Some("champ_select.counter_pick"))
            .unwrap();
        assert_eq!(
            counter.detalhe,
            Detalhe::Composto {
                antes: vec![],
                depois: vec![
                    Fragmento::Campeao("Voz11".into()),
                    Fragmento::Chave("champ_select.counter_alt"),
                    Fragmento::Campeao("Voz12".into())
                ],
            }
        );
        s.actions[0]
            .iter_mut()
            .find(|a| a.actor_cell_id == Some(5))
            .unwrap()
            .completed = true;
        let a = motor.avaliar(
            leitura(Fase::ChampSelect, Some(s.clone())),
            &meta,
            &catalogo,
            0.0,
        );
        assert_eq!(chaves(&a), ["champ_select.team_needs_ad"]);
        s.actions[0][0].is_in_progress = false;
        s.actions[0][0].completed = true;
        s.actions[0][0].champion_id = Some(11);
        let a = motor.avaliar(leitura(Fase::ChampSelect, Some(s)), &meta, &catalogo, 0.0);
        assert_eq!(chaves(&a), ["champ_select.matchup_tip_intro"]);
        assert!(a.invalidar_turno);
    }
}
