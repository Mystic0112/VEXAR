use std::{cell::Cell, rc::Rc, time::Duration};

use serde_json::{Value, json};
use vexar_core::{
    coach::{Coach, Relogio},
    config::Config,
    eventos::{Detalhe, Evento, Momento, Motor, Objetivo, Selecao},
    riot::Snapshot,
};

fn snapshot(tempo: f64, eventos: &[Value]) -> Snapshot {
    serde_json::from_value(json!({
        "gameData": { "gameTime": tempo, "gameMode": "CLASSIC", "mapNumber": 11 },
        "activePlayer": { "riotIdGameName": "Lume", "riotIdTagLine": "VXR" },
        "allPlayers": [
            { "riotId": "Lume#VXR", "summonerName": "LumeLegado", "team": "ORDER", "championName": "Aurelion Sol" },
            { "riotId": "Bruma#VXR", "team": "CHAOS", "championName": "Annie" }
        ],
        "events": { "Events": eventos }
    })).unwrap()
}

fn grupo(evento: &Evento) -> &str {
    match &evento.selecao {
        Some(Selecao::Grupo(grupo) | Selecao::Variantes { grupo, .. }) => grupo,
        Some(Selecao::Campeao { grupo, .. }) => grupo,
        None => "",
    }
}

#[test]
fn timeline_propria_avisos_roubo_troca_e_resultado() {
    let snapshots: Vec<Snapshot> =
        serde_json::from_str(include_str!("fixtures/timeline.json")).unwrap();
    let config = Config::default();
    let mut motor = Motor::default();
    let mut anterior = None;
    let mut eventos = Vec::new();
    for atual in &snapshots {
        eventos.extend(motor.avaliar(anterior, atual, &config));
        anterior = Some(atual);
    }
    let grupos: Vec<_> = eventos
        .iter()
        .map(grupo)
        .filter(|g| !g.is_empty())
        .collect();
    assert_eq!(
        grupos,
        [
            "system.opening",
            "objectives.dragon_spawn_60",
            "kill.trade_1",
            "objectives.dragon_spawn_30",
            "objectives.baron_secured_stolen",
            "system.win",
        ]
    );
    assert!(eventos.iter().any(|evento| evento.detalhe
        == Detalhe::Nascimento {
            objetivo: Objetivo::Dragao,
            momento: Momento::Agora,
        }));
    assert!(eventos.iter().any(|evento| matches!(
        evento.detalhe,
        Detalhe::Captura {
            objetivo: Objetivo::Baron,
            roubado: Some(true),
            aliado: Some(true),
            ..
        }
    )));
}

#[test]
fn multikill_tem_preferencia_sobre_troca_e_single() {
    let config = Config::default();
    for (quantidade, esperado) in [
        (2, "kill.double_kill"),
        (3, "kill.triple_kill"),
        (4, "kill.quadra_clips"),
        (5, "kill.penta_kill"),
    ] {
        let mut motor = Motor::default();
        let inicio = snapshot(200.0, &[]);
        assert!(motor.avaliar(None, &inicio, &config).is_empty());
        let mut registros = Vec::new();
        for n in 1..=quantidade {
            registros.push(json!({
                "EventName": "ChampionKill", "EventID": n, "EventTime": 202 + n,
                "KillerName": "LumeLegado", "VictimName": format!("Oponente{n}")
            }));
        }
        let t = f64::from(202 + quantidade);
        registros.push(
            json!({"EventName":"Multikill", "EventID": 20, "EventTime":t,
            "KillerName":"Lume#VXR", "KillStreak":quantidade}),
        );
        registros.push(
            json!({"EventName":"ChampionKill", "EventID": 21, "EventTime":t + 1.0,
            "KillerName":"Bruma", "VictimName":"Lume"}),
        );
        let combate = snapshot(t + 1.0, &registros);
        assert!(
            motor
                .avaliar(Some(&inicio), &combate, &config)
                .iter()
                .all(|e| e.categoria != "kill")
        );
        let janela_troca = snapshot(t + 6.0, &registros);
        assert!(
            motor
                .avaliar(Some(&combate), &janela_troca, &config)
                .iter()
                .all(|e| e.categoria != "kill")
        );
        let fim = snapshot(t + 10.0, &registros);
        let eventos = motor.avaliar(Some(&janela_troca), &fim, &config);
        assert_eq!(
            eventos
                .iter()
                .filter(|e| e.categoria == "kill")
                .map(grupo)
                .collect::<Vec<_>>(),
            [esperado]
        );
    }
}

#[test]
fn inicio_no_meio_ignora_historico_e_retrocesso_reinicia_ids() {
    let config = Config::default();
    let mut motor = Motor::default();
    let kill = json!({"EventName":"ChampionKill","EventID":1,"EventTime":798,"KillerName":"Lume"});
    let antigo = snapshot(
        800.0,
        &[
            kill.clone(),
            json!({"EventName":"BaronKill","EventID":2,
        "EventTime":790,"KillerName":"Bruma","Stolen":"False"}),
        ],
    );
    assert!(motor.avaliar(None, &antigo, &config).is_empty());
    let continua = snapshot(811.0, &[kill]);
    assert!(motor.avaliar(Some(&antigo), &continua, &config).is_empty());

    let nova = snapshot(2.0, &[]);
    assert_eq!(
        grupo(&motor.avaliar(Some(&antigo), &nova, &config)[0]),
        "system.opening"
    );
    let atual = snapshot(
        310.0,
        &[json!({"EventName":"DragonKill","EventID":2,"EventTime":308,
        "KillerName":"Bruma","DragonType":"Earth","Stolen":"False"})],
    );
    assert!(
        motor
            .avaliar(Some(&nova), &atual, &config)
            .iter()
            .any(|e| grupo(e) == "objectives.dragon_enemy_montanha")
    );
}

#[test]
fn objetivos_restritos_ao_classico_e_role_tem_lista_verificada() {
    let config = Config::default();
    let mut motor = Motor::default();
    let previo = snapshot(239.0, &[]);
    for (posicao, esperadas) in [
        ("BOTTOM", &[1, 2, 3, 4, 5, 6][..]),
        ("TOP", &[10, 11][..]),
        ("MIDDLE", &[13, 14, 15][..]),
        ("JUNGLE", &[17][..]),
        ("UTILITY", &[19, 20, 21][..]),
    ] {
        let mut atual = snapshot(240.0, &[]);
        atual.all_players[0].position = posicao.into();
        let eventos = motor.avaliar(Some(&previo), &atual, &config);
        assert!(
            matches!(&eventos[0].selecao, Some(Selecao::Variantes { grupo, numeros })
            if grupo == "objectives.dragon_spawn_60_role" && *numeros == esperadas)
        );
        atual.game_data.map_number = 12;
        assert!(motor.avaliar(Some(&previo), &atual, &config).is_empty());
        atual.game_data.map_number = 11;
        atual.game_data.game_mode = "ARAM".into();
        assert!(motor.avaliar(Some(&previo), &atual, &config).is_empty());
    }
}

#[derive(Clone, Default)]
struct RelogioFalso(Rc<Cell<Duration>>);

impl Relogio for RelogioFalso {
    fn agora(&self) -> Duration {
        self.0.get()
    }
}

fn evento(categoria: &'static str, chave: &str, ate: f64) -> Evento {
    Evento {
        categoria,
        selecao: Some(Selecao::Grupo(chave.into())),
        detalhe: Detalhe::Nenhum,
        tempo: 100.0,
        ate,
    }
}

#[test]
fn colisao_cooldown_validade_prioridade_e_sem_sobreposicao() {
    let relogio = RelogioFalso::default();
    let mut coach = Coach::novo(relogio.clone());
    let mut config = Config::default();
    config.categorias.insert("mental".into(), false);
    coach.receber(
        [
            evento("tips", "dica", 200.0),
            evento("build", "item", 200.0),
            evento("objectives", "primeiro", 200.0),
            evento("objectives", "segundo", 200.0),
            evento("kill", "abate", 105.0),
            evento("mental", "desligada", 200.0),
        ],
        100.0,
        &config,
    );
    let primeiro = coach.proximo(&config, 100.0).unwrap();
    assert_eq!(grupo(&primeiro), "primeiro");
    coach.iniciou(&primeiro);
    relogio.0.set(Duration::from_secs(1));
    assert!(coach.proximo(&config, 100.0).is_none());
    coach.terminou();
    assert!(coach.proximo(&config, 100.0).is_none());
    relogio.0.set(Duration::from_secs(3));
    assert_eq!(grupo(&coach.proximo(&config, 100.0).unwrap()), "segundo");
    assert_eq!(grupo(&coach.proximo(&config, 100.0).unwrap()), "abate");
    assert_eq!(grupo(&coach.proximo(&config, 100.0).unwrap()), "item");
    relogio.0.set(Duration::from_secs(8));
    assert!(coach.proximo(&config, 100.0).is_none());
    coach.receber([evento("objectives", "aviso", 115.0)], 100.0, &config);
    relogio.0.set(Duration::from_secs(13));
    assert!(coach.proximo(&config, 100.0).is_none());
}

#[test]
fn historico_parcial_nao_repete_evento_com_id_visto() {
    let mut motor = Motor::default();
    let config = Config::default();
    let inicio = snapshot(310.0, &[]);
    motor.avaliar(None, &inicio, &config);
    let evento = json!({"EventName":"DragonKill","EventID":7,"EventTime":311,
        "KillerName":"Lume","DragonType":"Water"});
    let captura = snapshot(311.0, std::slice::from_ref(&evento));
    assert_eq!(
        grupo(&motor.avaliar(Some(&inicio), &captura, &config)[0]),
        "objectives.dragon_ally_oceano"
    );
    let pausa = snapshot(312.0, &[]);
    assert!(motor.avaliar(Some(&captura), &pausa, &config).is_empty());
    let retorno = snapshot(313.0, &[evento]);
    assert!(motor.avaliar(Some(&pausa), &retorno, &config).is_empty());
}

#[test]
fn torres_e_inibidores_reconhecem_a_equipe_pelo_id_da_estrutura() {
    let inicio = snapshot(399.0, &[]);
    let config = Config::default();
    let mut motor = Motor::default();
    motor.avaliar(None, &inicio, &config);
    for (lado, tres, cinco, inhib) in [
        (
            "T2",
            "objectives.tower_advantage_3",
            "objectives.tower_advantage_5",
            "objectives.inhib_taken",
        ),
        (
            "T1",
            "objectives.tower_deficit_3",
            "objectives.tower_deficit_5",
            "objectives.inhib_lost",
        ),
    ] {
        let mut motor = Motor::default();
        motor.avaliar(None, &inicio, &config);
        let mut registros: Vec<_> = (1..=5)
            .map(|n| {
                json!({
                    "EventName": "TurretKilled", "EventID": n, "EventTime": 400 + n,
                    "TurretKilled": format!("Turret_{lado}_Fixture_{n}"),
                })
            })
            .collect();
        registros.push(
            json!({"EventName":"InhibKilled","EventID":6,"EventTime":407,
            "InhibKilled":format!("Barracks_{lado}_Fixture")}),
        );
        let eventos = motor.avaliar(Some(&inicio), &snapshot(408.0, &registros), &config);
        assert_eq!(
            eventos.iter().map(grupo).collect::<Vec<_>>(),
            [tres, cinco, inhib]
        );
    }
}

#[test]
fn shutdown_exige_confirmacao_e_build_exige_inventario() {
    let config = Config {
        plano_build: vec![3031, 9001],
        ..Config::default()
    };
    let mut motor = Motor::default();
    let mut inicio = snapshot(100.0, &[]);
    inicio.all_players[0].items = Some(Vec::new());
    motor.avaliar(None, &inicio, &config);
    let registros = [
        json!({"EventName":"ChampionKill","EventID":1,"EventTime":104,"KillerName":"Lume","Bounty":300}),
        json!({"EventName":"ChampionKill","EventID":2,"EventTime":120,"KillerName":"Lume","Shutdown":"True"}),
    ];
    let mut primeiro = snapshot(114.0, &registros[..1]);
    primeiro.all_players[0].items = Some(serde_json::from_value(json!([{"itemID":3031}])).unwrap());
    let eventos = motor.avaliar(Some(&inicio), &primeiro, &config);
    assert_eq!(
        eventos.iter().map(grupo).collect::<Vec<_>>(),
        ["kill.first_kill", "build.item_power.gume_do_infinito"]
    );
    let mut segundo = snapshot(130.0, &registros);
    segundo.all_players[0].items =
        Some(serde_json::from_value(json!([{"itemID":3031},{"itemID":9001}])).unwrap());
    let eventos = motor.avaliar(Some(&primeiro), &segundo, &config);
    assert_eq!(
        eventos.iter().map(grupo).collect::<Vec<_>>(),
        ["kill.shutdown", "build.item_acquired", "build.complete"]
    );
    assert!(motor.avaliar(Some(&segundo), &segundo, &config).is_empty());
}
