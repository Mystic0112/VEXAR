use serde_json::{Value, json};
use std::{cell::Cell, fs, rc::Rc, time::Duration};
use vexar_core::{
    coach::{Coach, Relogio},
    config::Config,
    eventos::{Detalhe, Evento, Motor, Selecao},
    metadados::{ErroMetadados, Metadados},
    riot::Snapshot,
};

fn quadro(t: u32) -> Value {
    json!({
        "gameData": { "gameTime": t, "mapNumber": 11, "gameMode":"CLASSIC" },
        "activePlayer": { "riotId": "Lume#VXR", "currentGold": 0, "championStats": {
            "currentHealth": 1000, "maxHealth": 1000, "resourceValue": 500, "resourceMax":500
        }},
        "allPlayers":[
            { "riotId":"Lume#VXR", "team":"ORDER", "position":"TOP", "championName":"Annie", "isDead":false,
              "level": 4, "scores": {"kills":0,"deaths":0,"assists":0,"creepScore":0}},
            { "riotId":"Bruma#VXR", "team":"CHAOS", "position":"TOP", "championName":"Anivia", "isDead":false,
              "level": 4, "scores": {"kills":0}},
            { "riotId":"Arco#VXR", "team":"CHAOS", "position":"JUNGLE", "championName":"Amumu", "isDead":false,
              "level": 4, "items": [{"itemID": 1101, "count":1,"slot":0}], "scores": {"kills":0}}
        ]
    })
}

#[derive(Default)]
struct Partida {
    motor: Motor,
    config: Config,
    anterior: Option<Snapshot>,
}

impl Partida {
    fn ler(&mut self, quadro: Value) -> Vec<Evento> {
        let atual = serde_json::from_value(quadro).unwrap();
        let eventos = self
            .motor
            .avaliar(self.anterior.as_ref(), &atual, &self.config);
        self.anterior = Some(atual);
        eventos
    }
}

fn tem(eventos: &[Evento], chave: &str) -> bool {
    eventos.iter().any(|e| e.chave() == Some(chave))
}

fn chaves(eventos: &[Evento], categoria: &str) -> Vec<String> {
    eventos
        .iter()
        .filter(|e| e.categoria == categoria)
        .filter_map(|e| e.chave().map(str::to_owned))
        .collect()
}

#[test]
fn ganks_usam_fallback_e_janelas_com_travas_sem_retroagir() {
    let mut p = Partida::default();
    assert!(chaves(&p.ler(quadro(160)), "jungle").is_empty());
    assert!(chaves(&p.ler(quadro(164)), "jungle").is_empty());
    assert_eq!(
        chaves(&p.ler(quadro(165)), "jungle"),
        ["jungle.gank_warning_1"]
    );
    assert!(chaves(&p.ler(quadro(166)), "jungle").is_empty());
    assert!(chaves(&p.ler(quadro(264)), "jungle").is_empty());
    assert_eq!(
        chaves(&p.ler(quadro(265)), "jungle"),
        ["jungle.gank_warning_2"]
    );
    assert!(chaves(&p.ler(quadro(266)), "jungle").is_empty());

    let mut p = Partida::default();
    assert!(chaves(&p.ler(quadro(179)), "jungle").is_empty());
    assert!(chaves(&p.ler(quadro(180)), "jungle").is_empty());
    assert!(chaves(&p.ler(quadro(296)), "jungle").is_empty());
    p.ler(quadro(1));
    assert!(tem(&p.ler(quadro(165)), "jungle.gank_warning_1"));
}

#[test]
fn spotted_exige_level_ou_inventario_novo_e_respeita_intervalo_e_expiracao() {
    let mut p = Partida::default();
    let mut q = quadro(800);
    assert!(chaves(&p.ler(q.clone()), "jungle").is_empty());
    q["gameData"]["gameTime"] = json!(801);
    q["allPlayers"][2]["scores"]["creepScore"] = json!(20);
    assert!(chaves(&p.ler(q.clone()), "jungle").is_empty());
    q["gameData"]["gameTime"] = json!(802);
    q["allPlayers"][2]["level"] = json!(5);
    let eventos = p.ler(q.clone());
    let aviso = eventos
        .iter()
        .find(|e| e.chave() == Some("jungle.spotted"))
        .unwrap();
    assert_eq!(aviso.ate, 808.0);
    q["gameData"]["gameTime"] = json!(821);
    q["allPlayers"][2]["items"][0]["count"] = json!(2);
    assert!(!tem(&p.ler(q.clone()), "jungle.spotted"));
    q["gameData"]["gameTime"] = json!(822);
    q["allPlayers"][2]["items"][0]["slot"] = json!(1);
    assert!(tem(&p.ler(q.clone()), "jungle.spotted"));
    q["gameData"]["gameTime"] = json!(900);
    q["allPlayers"][2]["level"] = json!(6);
    assert!(!tem(&p.ler(q), "jungle.spotted"));
}

#[test]
fn morte_do_jungler_uma_vez_e_retorno_sem_avistamento_artificial() {
    let mut p = Partida::default();
    let mut q = quadro(440);
    p.ler(q.clone());
    q["gameData"]["gameTime"] = json!(446);
    q["allPlayers"][2]["isDead"] = json!(true);
    q["allPlayers"][2]["respawnTimer"] = json!(0.9);
    assert!(!tem(&p.ler(q.clone()), "jungle.aggressive_dead"));
    q["gameData"]["gameTime"] = json!(447);
    q["allPlayers"][2]["respawnTimer"] = json!(7);
    assert!(tem(&p.ler(q.clone()), "jungle.aggressive_dead"));
    q["gameData"]["gameTime"] = json!(448);
    assert!(!tem(&p.ler(q.clone()), "jungle.aggressive_dead"));
    q["gameData"]["gameTime"] = json!(456);
    q["allPlayers"][2]["isDead"] = json!(false);
    assert!(!tem(&p.ler(q.clone()), "jungle.spotted"));
    q["gameData"]["gameTime"] = json!(481);
    q["allPlayers"][2]["isDead"] = json!(true);
    assert!(!tem(&p.ler(q), "jungle.aggressive_dead"));
}

#[test]
fn nivel_seis_local_inimigo_selva_e_diferenca_com_travas() {
    let mut p = Partida::default();
    p.ler(quadro(140));
    let mut q = quadro(150);
    q["allPlayers"][1]["level"] = json!(6);
    assert!(tem(&p.ler(q.clone()), "tips.enemy_level6"));
    q["gameData"]["gameTime"] = json!(151);
    q["allPlayers"][1]["level"] = json!(7);
    assert_eq!(chaves(&p.ler(q.clone()), "tips"), ["tips.level_behind"]);
    q["gameData"]["gameTime"] = json!(300);
    q["allPlayers"][0]["level"] = json!(11);
    assert!(chaves(&p.ler(q.clone()), "tips").is_empty());
    q["gameData"]["gameTime"] = json!(301);
    assert_eq!(chaves(&p.ler(q.clone()), "tips"), ["tips.level_ahead"]);
    q["gameData"]["gameTime"] = json!(451);
    assert!(chaves(&p.ler(q), "tips").is_empty());

    for (rota, chave) in [
        ("TOP", "tips.level6_first"),
        ("JUNGLE", "tips.level6_jungle"),
    ] {
        let mut p = Partida::default();
        p.ler(quadro(570));
        let mut q = quadro(601);
        q["allPlayers"][0]["position"] = json!(rota);
        q["allPlayers"][0]["level"] = json!(6);
        assert!(tem(&p.ler(q.clone()), chave));
        q["gameData"]["gameTime"] = json!(602);
        assert!(!tem(&p.ler(q), chave));
    }
    let mut p = Partida::default();
    p.ler(quadro(599));
    let mut q = quadro(601);
    q["allPlayers"][1]["level"] = json!(6);
    assert!(!tem(&p.ler(q), "tips.enemy_level6"));
}

#[test]
fn farm_de_rota_e_selva_cortes_kda_e_tempo() {
    for (rota, cs, k, chave10, chave_periodica) in [
        ("TOP", 80, 0, "tips.cs_at_10_good", "tips.cs_per_min_great"),
        ("TOP", 70, 0, "tips.cs_at_10_ok", "tips.cs_per_min_good"),
        ("TOP", 49, 3, "tips.cs_at_10_low", "tips.cs_per_min_low"),
        ("TOP", 49, 4, "tips.cs_at_10_kda", "tips.cs_per_min_low"),
        (
            "JUNGLE",
            65,
            0,
            "tips.jungle_cs_at_10_great",
            "tips.jungle_cs_great",
        ),
        (
            "JUNGLE",
            50,
            0,
            "tips.jungle_cs_at_10_ok",
            "tips.jungle_cs_ok",
        ),
        (
            "JUNGLE",
            31,
            0,
            "tips.jungle_cs_at_10_low",
            "tips.jungle_cs_low",
        ),
    ] {
        let mut p = Partida::default();
        p.ler(quadro(599));
        let mut q = quadro(600);
        q["allPlayers"][0]["position"] = json!(rota);
        q["allPlayers"][0]["scores"] = json!({"kills":k,"deaths":2,"assists":0,"creepScore":cs});
        assert!(tem(&p.ler(q.clone()), chave10), "{chave10}");
        q["gameData"]["gameTime"] = json!(639);
        assert!(!tem(&p.ler(q.clone()), chave10));
        q["allPlayers"][0]["scores"]["creepScore"] = json!(cs * 3 / 2);
        q["gameData"]["gameTime"] = json!(900);
        assert!(!tem(&p.ler(q.clone()), chave_periodica));
        q["gameData"]["gameTime"] = json!(901);
        assert!(tem(&p.ler(q.clone()), chave_periodica));
        q["gameData"]["gameTime"] = json!(1200);
        assert!(!tem(&p.ler(q.clone()), chave_periodica));
        q["gameData"]["gameTime"] = json!(2100);
        assert!(!tem(&p.ler(q), chave_periodica));
    }
    let mut p = Partida::default();
    p.ler(quadro(599));
    assert!(!tem(&p.ler(quadro(640)), "tips.cs_at_10_low"));
}

#[test]
fn recalls_tem_precedencia_intervalo_teto_e_vida_valida() {
    for (vida, gold, recurso, chave) in [
        (250, 2500, 0, "mental.recall_urgent"),
        (350, 2500, 75, "mental.recall_no_resources"),
        (500, 2500, 200, "mental.recall_gold_sitting"),
    ] {
        let mut p = Partida::default();
        p.ler(quadro(178));
        let mut q = quadro(179);
        q["activePlayer"]["currentGold"] = json!(gold);
        q["activePlayer"]["championStats"]["currentHealth"] = json!(vida);
        q["activePlayer"]["championStats"]["resourceValue"] = json!(recurso);
        let recalls = |eventos: &[Evento]| {
            chaves(eventos, "mental")
                .into_iter()
                .filter(|k| k.starts_with("mental.recall_"))
                .collect::<Vec<_>>()
        };
        assert!(recalls(&p.ler(q.clone())).is_empty());
        for t in [180, 240, 300, 360, 420] {
            q["gameData"]["gameTime"] = json!(t);
            assert_eq!(recalls(&p.ler(q.clone())), [chave]);
            q["gameData"]["gameTime"] = json!(t + 59);
            assert!(recalls(&p.ler(q.clone())).is_empty());
        }
        q["gameData"]["gameTime"] = json!(480);
        assert!(recalls(&p.ler(q)).is_empty());
    }
    let mut p = Partida::default();
    p.ler(quadro(180));
    let mut q = quadro(181);
    q["activePlayer"]["currentGold"] = json!(900);
    q["activePlayer"]["championStats"]
        .as_object_mut()
        .unwrap()
        .remove("maxHealth");
    assert!(!tem(&p.ler(q), "mental.recall_urgent"));
}

#[test]
fn reset_e_troca_tem_janela_e_travas() {
    for (rota, chave) in [
        ("TOP", "mental.early_reset_lane"),
        ("JUNGLE", "mental.early_reset_jungle"),
    ] {
        let mut p = Partida::default();
        p.ler(quadro(85));
        let mut q = quadro(89);
        q["activePlayer"]["currentGold"] = json!(1400);
        q["allPlayers"][0]["position"] = json!(rota);
        assert!(!tem(&p.ler(q.clone()), chave));
        q["gameData"]["gameTime"] = json!(90);
        assert!(tem(&p.ler(q.clone()), chave));
        q["gameData"]["gameTime"] = json!(91);
        assert!(!tem(&p.ler(q), chave));
    }
    let mut p = Partida::default();
    p.ler(quadro(200));
    let mut q = quadro(201);
    q["activePlayer"]["championStats"]["currentHealth"] = json!(850);
    assert!(!tem(&p.ler(q.clone()), "mental.early_trade_praise"));
    q["gameData"]["gameTime"] = json!(205);
    assert!(tem(&p.ler(q.clone()), "mental.early_trade_praise"));
    q["gameData"]["gameTime"] = json!(206);
    q["activePlayer"]["championStats"]["currentHealth"] = json!(1000);
    p.ler(q.clone());
    q["gameData"]["gameTime"] = json!(207);
    q["activePlayer"]["championStats"]["currentHealth"] = json!(830);
    p.ler(q.clone());
    q["gameData"]["gameTime"] = json!(211);
    q["allPlayers"][0]["scores"]["deaths"] = json!(1);
    assert!(!tem(&p.ler(q), "mental.early_trade_praise"));
}

#[test]
fn vantagem_e_ace_rearmam_apos_janela() {
    for (n, chave) in [
        (3, "mental.advantage_clips.1"),
        (4, "mental.advantage_clips.2"),
        (5, "mental.ace_clips"),
    ] {
        let mut p = Partida::default();
        let mut q = quadro(1000);
        let jogadores = q["allPlayers"].as_array_mut().unwrap();
        for i in 3..=5 {
            jogadores.push(json!({"riotId":format!("Inimigo{i}"), "team":"CHAOS", "isDead":false, "scores":{"kills":0}}));
        }
        p.ler(q.clone());
        q["gameData"]["gameTime"] = json!(1001);
        for i in 1..=n {
            q["allPlayers"][i]["isDead"] = json!(true);
        }
        assert!(tem(&p.ler(q.clone()), chave));
        q["gameData"]["gameTime"] = json!(1002);
        assert!(!tem(&p.ler(q.clone()), chave));
        q["gameData"]["gameTime"] = json!(1017);
        for i in 1..=n {
            q["allPlayers"][i]["isDead"] = json!(false);
        }
        assert!(!tem(&p.ler(q.clone()), chave));
        q["gameData"]["gameTime"] = json!(1018);
        for i in 1..=n {
            q["allPlayers"][i]["isDead"] = json!(true);
        }
        assert!(tem(&p.ler(q), chave));
    }
}

#[test]
fn periodico_completa_pick_late_e_suporte_sem_repetir() {
    for (saldo, rota, pick, late) in [
        (3, "TOP", "mental.pick_winning", "mental.late_winning"),
        (0, "TOP", "mental.pick_close", "mental.late_close"),
        (-3, "TOP", "mental.pick_losing", "mental.late_losing"),
        (
            -3,
            "UTILITY",
            "mental.pick_losing",
            "mental.late_losing_support",
        ),
    ] {
        let mut p = Partida::default();
        p.ler(quadro(1));
        let mut q = quadro(240);
        q["allPlayers"][0]["position"] = json!(rota);
        if saldo >= 0 {
            q["allPlayers"][0]["scores"]["kills"] = json!(saldo);
        } else {
            q["allPlayers"][1]["scores"]["kills"] = json!(-saldo);
        }
        assert!(!tem(&p.ler(q.clone()), pick));
        q["gameData"]["gameTime"] = json!(241);
        assert!(tem(&p.ler(q.clone()), pick));
        q["gameData"]["gameTime"] = json!(242);
        assert!(!tem(&p.ler(q.clone()), pick));
        q["gameData"]["gameTime"] = json!(1500);
        assert!(tem(&p.ler(q.clone()), late));
        q["gameData"]["gameTime"] = json!(1501);
        assert!(!tem(&p.ler(q), late));
    }
}

#[test]
fn metadata_opcional_aliases_e_scales() {
    let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let caminho = pasta.path().join("champion-metadata.json");
    let campeoes = serde_json::from_value::<Vec<vexar_core::dados::Campeao>>(json!([
        {"key":"Anivia","canonical":"anivia","name_en":"Anivia","name_pt":"Fênix de Gelo"}
    ]))
    .unwrap();
    assert!(Metadados::carregar(pasta.path(), &campeoes).is_ok());
    fs::write(&caminho, "{").unwrap();
    assert!(matches!(
        Metadados::carregar(pasta.path(), &campeoes),
        Err(ErroMetadados::Json(_))
    ));
    fs::write(&caminho, r#"{"AMUMU":{"first_gank_secs":180},"ANNIE":{"scaling_level":5},"anivia":{"scaling_level":6}}"#).unwrap();
    let mut p = Partida {
        motor: Motor::com_metadados(Metadados::carregar(pasta.path(), &campeoes).unwrap()),
        ..Partida::default()
    };
    let mut q = quadro(140);
    q["allPlayers"][0]["level"] = json!(3);
    p.ler(q.clone());
    q["allPlayers"][0]["level"] = json!(4);
    q["gameData"]["gameTime"] = json!(150);
    let eventos = p.ler(q);
    assert!(tem(&eventos, "jungle.gank_warning_1"));
    assert!(tem(&eventos, "mental.my_spike_soon_clips"));
    let mut q = quadro(839);
    q["allPlayers"][1]["championName"] = json!("Fênix de Gelo");
    q["allPlayers"][1]["level"] = json!(5);
    assert!(!tem(&p.ler(q.clone()), "mental.enemy_spike_soon_clips"));
    q["gameData"]["gameTime"] = json!(840);
    assert!(tem(&p.ler(q.clone()), "mental.enemy_spike_soon_clips"));
    q["allPlayers"][1]["level"] = json!(6);
    q["gameData"]["gameTime"] = json!(841);
    assert!(
        p.ler(q.clone())
            .iter()
            .any(|e| matches!(&e.detalhe, Detalhe::PicoInimigo { minutos: 14, .. }))
    );
    q["gameData"]["gameTime"] = json!(842);
    assert!(!tem(&p.ler(q.clone()), "mental.enemy_spike.1"));
    let mut sem = Partida::default();
    sem.ler(quadro(839));
    assert!(!tem(&sem.ler(q), "mental.enemy_spike.1"));
}

#[test]
fn sem_rota_aram_campos_ausentes_e_sem_respawn() {
    for (modo, mapa, rota) in [
        ("ARAM", 12, "TOP"),
        ("PRACTICETOOL", 11, "TOP"),
        ("CLASSIC", 11, ""),
    ] {
        let mut p = Partida::default();
        let mut q = quadro(155);
        q["gameData"]["gameMode"] = json!(modo);
        q["gameData"]["mapNumber"] = json!(mapa);
        q["allPlayers"][0]["position"] = json!(rota);
        p.ler(q.clone());
        q["gameData"]["gameTime"] = json!(180);
        q["allPlayers"][1]["level"] = json!(6);
        q["allPlayers"][2]["level"] = json!(5);
        let e = p.ler(q);
        assert!(chaves(&e, "tips").is_empty() && chaves(&e, "jungle").is_empty());
    }
    let mut p = Partida::default();
    p.ler(quadro(599));
    let eventos = p.ler(json!({"gameData":{"gameTime":600,"gameMode":"CLASSIC","mapNumber":11}}));
    assert!(eventos.is_empty());
    let mut q = quadro(601);
    q["allPlayers"][0]["isDead"] = json!(true);
    q["allPlayers"][0]["respawnTimer"] = json!(12);
    assert!(!tem(&p.ler(q), "mental.respawn"));
}

#[derive(Clone, Default)]
struct RelogioTeste(Rc<Cell<Duration>>);
impl Relogio for RelogioTeste {
    fn agora(&self) -> Duration {
        self.0.get()
    }
}

#[test]
fn avistos_e_recall_passam_pelo_pico_e_pelo_cooldown_da_categoria() {
    let mut p = Partida::default();
    let q = quadro(164);
    p.ler(q);
    let relo = RelogioTeste::default();
    let mut coach = Coach::novo(relo.clone());
    p.config.cooldowns.por_categoria.insert("jungle".into(), 90);
    let fala = p.ler(quadro(165));
    coach.receber(fala, 165.0, &p.config);
    assert_eq!(
        coach.proximo(&p.config, 165.0).unwrap().chave(),
        Some("jungle.gank_warning_1")
    );
    coach.iniciou(&Evento {
        categoria: "jungle",
        tempo: 165.0,
        ate: 170.0,
        selecao: Some(Selecao::Grupo("jungle.gank_warning_1".into())),
        detalhe: Detalhe::Nenhum,
    });
    coach.terminou();
    let mut q = quadro(180);
    q["allPlayers"][2]["level"] = json!(5);
    q["activePlayer"]["currentGold"] = json!(900);
    q["activePlayer"]["championStats"]["currentHealth"] = json!(200);
    q["events"] = json!({"Events": [{"EventName":"ChampionKill","EventID":1,"EventTime":179}]});
    let eventos = p.ler(q);
    assert!(tem(&eventos, "jungle.spotted") && tem(&eventos, "mental.recall_urgent"));
    relo.0.set(Duration::from_secs(15));
    coach.receber(eventos, 180.0, &p.config);
    assert_eq!(
        coach.proximo(&p.config, 180.0).unwrap().chave(),
        Some("jungle.spotted")
    );
    assert_eq!(
        coach.proximo(&p.config, 180.0).unwrap().chave(),
        Some("mental.recall_urgent")
    );
    let fake = Evento {
        categoria: "jungle",
        detalhe: Detalhe::Nenhum,
        tempo: 180.0,
        ate: 186.0,
        selecao: Some(Selecao::Grupo("jungle.spotted".into())),
    };
    coach.receber([fake], 180.0, &p.config);
    relo.0.set(Duration::from_secs(21));
    assert!(coach.proximo(&p.config, 180.0).is_none());
}

#[test]
fn configuracao_antiga_ativa_categoria_e_permanece_editavel() {
    let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let caminho = pasta.path().join("config.toml");
    fs::write(
        &caminho,
        "[categorias]\nmental = false\n[cooldowns]\nintervalo_minimo = 1",
    )
    .unwrap();
    let mut cfg = Config::carregar(&caminho).unwrap();
    assert!(cfg.categoria_ligada("jungle"));
    assert!(!cfg.categoria_ligada("mental"));
    assert_eq!(cfg.cooldowns.jungle_spotted, 20);
    cfg.cooldowns.jungle_spotted = 25;
    cfg.salvar(&caminho).unwrap();
    assert_eq!(
        Config::carregar(&caminho).unwrap().cooldowns.jungle_spotted,
        25
    );
}

#[test]
fn reset_sem_registro_consumido_e_jungler_local_nao_recebe_gank() {
    let mut p = Partida::default();
    p.ler(quadro(95));
    let mut q = quadro(100);
    q["activePlayer"]["currentGold"] = json!(1400);
    q["activePlayer"]["riotId"] = json!("SemRegistro");
    assert!(!tem(&p.ler(q), "mental.early_reset_lane"));
    let mut q = quadro(101);
    q["activePlayer"]["currentGold"] = json!(1400);
    assert!(!tem(&p.ler(q.clone()), "mental.early_reset_lane"));
    q["gameData"]["gameTime"] = json!(165);
    q["allPlayers"][0]["position"] = json!("JUNGLE");
    assert!(!tem(&p.ler(q), "jungle.gank_warning_1"));
}

#[test]
fn mapa_preserva_ciclo_e_cadencia_nas_fronteiras() {
    for (rota, longo) in [
        ("TOP", "minimap.pick_long"),
        ("JUNGLE", "minimap.pick_long_jg"),
    ] {
        let mut p = Partida::default();
        let frame = |t| {
            let mut q = quadro(t);
            q["allPlayers"][0]["position"] = json!(rota);
            q
        };
        p.ler(frame(1));
        for t in [40, 70, 100, 130] {
            assert!(tem(&p.ler(frame(t)), "minimap.pick_short"));
            assert!(chaves(&p.ler(frame(t + 1)), "minimap").is_empty());
        }
        assert!(tem(&p.ler(frame(160)), longo));
        for (inicio, intervalo) in [(300, 35), (600, 40), (900, 50), (1500, 60)] {
            assert!(!chaves(&p.ler(frame(inicio)), "minimap").is_empty());
            assert!(chaves(&p.ler(frame(inicio + intervalo - 1)), "minimap").is_empty());
            assert!(!chaves(&p.ler(frame(inicio + intervalo)), "minimap").is_empty());
        }
    }
}

#[test]
fn visao_respeita_colocacao_progresso_oracle_e_nivel() {
    let mut p = Partida::default();
    let frame = |t, rota, wards, nivel, trinket| {
        let mut q = quadro(t);
        q["allPlayers"][0]["position"] = json!(rota);
        q["allPlayers"][0]["scores"]["wardScore"] = json!(wards);
        q["allPlayers"][0]["level"] = json!(nivel);
        q["allPlayers"][0]["items"] = json!([{"itemID":trinket}]);
        q
    };
    p.ler(frame(179, "UTILITY", 0.0, 8, 3340));
    p.ler(frame(180, "UTILITY", 0.0, 8, 3340));
    assert!(!tem(
        &p.ler(frame(299, "UTILITY", 0.0, 8, 3340)),
        "ward.pick_place_support"
    ));
    assert!(tem(
        &p.ler(frame(300, "UTILITY", 0.0, 8, 3340)),
        "ward.pick_place_support"
    ));
    assert!(tem(
        &p.ler(frame(359, "UTILITY", 0.5, 8, 3340)),
        "ward.pick_ward_coaching"
    ));
    assert!(!tem(
        &p.ler(frame(420, "UTILITY", 0.5, 8, 3340)),
        "ward.pick_place_support"
    ));

    for (rota, chave) in [
        ("MIDDLE", "ward.pick_upgrade_mid"),
        ("BOTTOM", "ward.pick_upgrade_adc"),
        ("TOP", "ward.pick_upgrade_red"),
        ("JUNGLE", "ward.pick_jungle_oracle_early"),
    ] {
        let mut p = Partida::default();
        p.ler(frame(179, rota, 1.0, 8, 3340));
        assert!(tem(&p.ler(frame(180, rota, 1.0, 9, 3340)), chave));
        assert!(!tem(&p.ler(frame(181, rota, 1.0, 9, 3340)), chave));
        assert!(!tem(&p.ler(frame(361, rota, 1.0, 12, 3364)), chave));
    }
}

#[test]
fn papel_por_rota_e_alertas_de_vida_baixa() {
    for (rota, t, chave) in [
        ("TOP", 240, "coach_role.top_tp_obj_reminder"),
        ("JUNGLE", 80, "coach_role.jg_early_map_tip"),
        ("MIDDLE", 555, "coach_role.mid_obj_priority.1"),
        ("BOTTOM", 480, "coach_role.adc_cs_great"),
        ("UTILITY", 420, "coach_role.sup_vision_low"),
    ] {
        let mut p = Partida::default();
        p.ler(quadro(t - 2));
        let mut q = quadro(t);
        q["allPlayers"][0]["position"] = json!(rota);
        q["allPlayers"][0]["scores"]["creepScore"] = json!(70);
        q["allPlayers"][0]["scores"]["wardScore"] = json!(0);
        q["allPlayers"][0]["summonerSpells"]["summonerSpellOne"]["rawDisplayName"] =
            json!("SummonerTeleport");
        assert!(tem(&p.ler(q.clone()), chave), "{chave}");
        q["gameData"]["gameTime"] = json!(t + 1);
        assert!(!tem(&p.ler(q), chave));
    }
    let mut p = Partida::default();
    p.ler(quadro(150));
    let mut q = quadro(160);
    q["allPlayers"][0]["items"] = json!([{"itemID":3026}]);
    q["allPlayers"][0]["summonerSpells"]["summonerSpellOne"]["displayName"] = json!("Barreira");
    q["activePlayer"]["championStats"]["currentHealth"] = json!(350);
    let e = p.ler(q.clone());
    for chave in ["coach_role.ga_low_hp_warning", "coach_role.barrier_warning"] {
        let evento = e.iter().find(|e| e.chave() == Some(chave)).unwrap();
        assert!(vexar_core::coach::urgente(evento));
        assert!(!vexar_core::coach::interrompivel(evento));
    }
    q["gameData"]["gameTime"] = json!(161);
    assert!(!tem(&p.ler(q), "coach_role.barrier_warning"));
}

#[test]
fn assistencias_marco_nemesis_e_level2_nao_duplicam() {
    let mut p = Partida::default();
    let mut q = quadro(135);
    q["allPlayers"][0]["position"] = json!("UTILITY");
    p.ler(q.clone());
    let mut eventos = Vec::new();
    for i in 1..=5 {
        eventos.push(
            json!({"EventName":"ChampionKill","EventID":i,"EventTime":135+i,
            "KillerName":"Aliado","VictimName":"Bruma","Assisters":["Lume#VXR"]}),
        );
        q["gameData"]["gameTime"] = json!(135 + i);
        q["events"] = json!({"Events":eventos});
        let e = p.ler(q.clone());
        assert!(tem(
            &e,
            if i == 5 {
                "kill.sup_multi_assist.5"
            } else {
                "kill.assists"
            }
        ));
        assert!(!tem(&p.ler(q.clone()), "kill.assists"));
    }
    for i in 6..=9 {
        let t = 145 + i * 10;
        eventos.push(json!({"EventName":"ChampionKill","EventID":i,"EventTime":t,"KillerName":"Bruma","VictimName":"Lume"}));
        q["gameData"]["gameTime"] = json!(t);
        q["events"] = json!({"Events":eventos});
        assert_eq!(tem(&p.ler(q.clone()), "kill.nemesis"), i == 8);
    }

    let mut p = Partida::default();
    p.ler(quadro(100));
    let mut q = quadro(101);
    q["activePlayer"]["level"] = json!(2);
    q["allPlayers"][1]["level"] = json!(1);
    q["events"] = json!({"Events":[{"EventName":"ChampionKill","EventID":1,"EventTime":101,"KillerName":"Lume","VictimName":"Bruma"}]});
    p.ler(q.clone());
    q["gameData"]["gameTime"] = json!(111);
    assert_eq!(chaves(&p.ler(q), "kill"), ["kill.level2_kill"]);
}

#[test]
fn build_anuncia_plano_com_catalogo_e_guarda_a_janela_inicial() {
    let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    fs::write(pasta.path().join("itens.json"), r#"{"3031":{"chave_voz":"gume_do_infinito","custo":3400,"bota":false},"3026":{"chave_voz":"anjo_guardiao","custo":3200,"bota":false}}"#).unwrap();
    let mut p = Partida {
        config: Config {
            plano_build: vec![3031, 3026],
            ..Config::default()
        },
        motor: Motor::com_metadados(Metadados::carregar(pasta.path(), &[]).unwrap()),
        ..Partida::default()
    };
    let frame = |t, itens: Vec<u32>, ouro| {
        let mut q = quadro(t);
        q["allPlayers"][0]["items"] = json!(
            itens
                .into_iter()
                .map(|id| json!({"itemID":id}))
                .collect::<Vec<_>>()
        );
        q["activePlayer"]["currentGold"] = json!(ouro);
        q
    };
    p.ler(frame(1, vec![3340], 0));
    assert!(tem(
        &p.ler(frame(15, vec![3340], 0)),
        "build.first_core_item"
    ));
    assert!(tem(
        &p.ler(frame(30, vec![3340], 0)),
        "build.no_starter_item"
    ));
    assert!(!tem(
        &p.ler(frame(31, vec![3340], 0)),
        "build.no_starter_item"
    ));
    assert!(tem(
        &p.ler(frame(400, vec![3340], 3400)),
        "build.item_affordable"
    ));
    assert!(!tem(
        &p.ler(frame(401, vec![3340], 3400)),
        "build.item_affordable"
    ));
    assert!(tem(
        &p.ler(frame(410, vec![3340, 3031], 0)),
        "build.next_item"
    ));
    assert!(tem(
        &p.ler(frame(780, vec![3340, 3031], 0)),
        "build.no_boots"
    ));
    assert!(!tem(
        &p.ler(frame(781, vec![3340, 3031], 0)),
        "build.no_boots"
    ));
}

#[test]
fn vastilavas_janela_placar_alma_tipificada_e_torre_base() {
    let mut p = Partida::default();
    p.ler(quadro(419));
    assert!(tem(&p.ler(quadro(420)), "objectives.grubs_spawn_60"));
    assert!(!tem(&p.ler(quadro(421)), "objectives.grubs_spawn_60"));
    assert!(!tem(&p.ler(quadro(455)), "objectives.grubs_spawn_30"));
    let mut q = quadro(480);
    let mut acumulado = Vec::new();
    for (i, (lado, chave)) in [
        ("Lume", "objectives.grubs_ally_1"),
        ("Bruma", "objectives.grubs_split_one_left"),
        ("Lume", "objectives.grubs_ended_ally"),
    ]
    .into_iter()
    .enumerate()
    {
        q["gameData"]["gameTime"] = json!(481 + i);
        acumulado
            .push(json!({"EventName":"HordeKill","EventTime":481+i,"EventID":i,"KillerName":lado}));
        q["events"] = json!({"Events":acumulado});
        assert!(tem(&p.ler(q.clone()), chave));
    }
    for i in 1..=4 {
        let t = 500 + 300 * i;
        q["gameData"]["gameTime"] = json!(t);
        acumulado.push(
            json!({"EventName":"DragonKill","EventTime":t,"EventID":i+10,
            "KillerName":"Lume","DragonType":"Earth"}),
        );
        q["events"] = json!({"Events":acumulado});
        let e = p.ler(q.clone());
        if i == 4 {
            assert!(e.iter().any(
                |e| matches!(&e.selecao, Some(Selecao::Variantes { grupo, numeros })
                if grupo == "objectives.soul_own_typed" && *numeros == [7, 8])
            ));
            assert!(!tem(&e, "objectives.dragon_ally_montanha"));
        }
    }
    q["gameData"]["gameTime"] = json!(1701);
    acumulado.push(json!({"EventName":"TurretKilled","EventTime":1701,"EventID":22,"TurretKilled":"Turret_TChaos_P1_A"}));
    q["events"] = json!({"Events":acumulado});
    assert!(tem(&p.ler(q), "objectives.tower_base_taken"));
}

#[test]
fn fila_so_libera_urgente_apos_confirmacao_do_player() {
    let relo = RelogioTeste::default();
    let config = Config::default();
    let mut coach = Coach::novo(relo.clone());
    let evento = |categoria, chave: &str| Evento {
        categoria,
        detalhe: Detalhe::Nenhum,
        tempo: 100.0,
        ate: 130.0,
        selecao: Some(Selecao::Grupo(chave.into())),
    };
    coach.receber([evento("ward", "ward.pick_place")], 100.0, &config);
    let fala = coach.proximo(&config, 100.0).unwrap();
    assert!(vexar_core::coach::interrompivel(&fala));
    coach.iniciou(&fala);
    coach.receber([evento("jungle", "jungle.spotted")], 100.0, &config);
    assert!(coach.tem_urgente(&config, 100.0));
    assert!(coach.proximo(&config, 100.0).is_none());
    coach.interrompeu();
    let alerta = coach.proximo(&config, 100.0).unwrap();
    assert_eq!(alerta.chave(), Some("jungle.spotted"));
    assert!(!vexar_core::coach::interrompivel(&alerta));
    coach.iniciou(&alerta);
    relo.0.set(Duration::from_secs(3));
    coach.terminou();
    assert!(coach.proximo(&config, 100.0).is_none());
}
