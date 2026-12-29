use serde_json::json;
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::Duration,
};
use thiserror::Error;
use vexar_core::{
    coach::{Coach, Relogio, interrompivel},
    config::Config,
    dados::{Campeao, Snapshot},
    eventos::{Evento, Motor, Selecao},
    voz::{ErroVoz, Vozes},
};

const ROTAS: [&str; 5] = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"];
const NOMES: [&str; 5] = ["Topo", "Selva", "Meio", "Atirador", "Suporte"];

#[derive(Debug, Error)]
pub enum ErroSimulado {
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Voz(#[from] ErroVoz),
    #[error("Fala expirada na simulação ({0}).")]
    Expirada(String),
}

#[derive(Clone, Default)]
struct RelogioSimulado(Rc<Cell<Duration>>);
impl Relogio for RelogioSimulado {
    fn agora(&self) -> Duration {
        self.0.get()
    }
}

pub type Contagens = BTreeMap<&'static str, usize>;

pub fn rotas(
    config: &Config,
    mut vozes: Option<&mut Vozes>,
    campeoes: &[Campeao],
) -> Result<Vec<(&'static str, Contagens)>, ErroSimulado> {
    let mut resultado = Vec::new();
    let mut verificados = BTreeSet::new();
    for (i, nome) in NOMES.into_iter().enumerate() {
        let mut motor = Motor::default();
        let relogio = RelogioSimulado::default();
        let mut coach = Coach::novo(relogio.clone());
        let mut anterior = None;
        let mut tocando: Option<(Evento, Duration)> = None;
        let mut totais = BTreeMap::new();
        for tick in 0..4500 {
            let instante = Duration::from_millis(tick * 400);
            relogio.0.set(instante);
            let tempo = instante.as_secs_f64();
            let atual = quadro(i, tempo)?;
            let eventos = motor.avaliar(anterior.as_ref(), &atual, config);
            if let Some(vozes) = vozes.as_deref_mut() {
                for e in &eventos {
                    let Some(selecao) = &e.selecao else {
                        continue;
                    };
                    if verificados.insert(format!("{selecao:?}/{:?}", e.detalhe)) {
                        verificar(vozes, campeoes, config, selecao, e)?;
                    }
                }
            }
            coach.receber(eventos, tempo, config);
            if let Some((evento, fim)) = &tocando {
                if instante >= *fim {
                    coach.terminou();
                    tocando = None;
                } else if interrompivel(evento) && coach.tem_urgente(config, tempo) {
                    coach.interrompeu();
                    tocando = None;
                }
            }
            if let Some(evento) = coach.proximo(config, tempo) {
                if evento.ate <= tempo {
                    return Err(ErroSimulado::Expirada(
                        evento.chave().unwrap_or_default().into(),
                    ));
                }
                *totais.entry(evento.categoria).or_insert(0) += 1;
                coach.iniciou(&evento);
                // Modelo fixo para comparar rotas de forma reproduzível.
                tocando = Some((evento, instante + Duration::from_millis(2400)));
            }
            anterior = Some(atual);
        }
        resultado.push((nome, totais));
    }
    Ok(resultado)
}

fn verificar(
    vozes: &mut Vozes,
    campeoes: &[Campeao],
    config: &Config,
    selecao: &Selecao,
    e: &Evento,
) -> Result<(), ErroVoz> {
    let chaves = if let Selecao::Variantes { grupo, numeros } = selecao {
        numeros.iter().map(|n| format!("{grupo}.{n}")).collect()
    } else {
        vozes.candidatos(selecao, campeoes)
    };
    if chaves.is_empty() {
        return Err(ErroVoz::Ausente(format!("{selecao:?}")));
    }
    for chave in chaves {
        let clipe = vozes
            .clipe(&config.voz, &chave)
            .ok_or(ErroVoz::Ausente(chave))?;
        vozes.sequencia(clipe, &e.detalhe, campeoes)?;
    }
    Ok(())
}

fn quadro(rota: usize, t: f64) -> Result<Snapshot, serde_json::Error> {
    let segundo = t.floor() as u32;
    let lado = ["Aatrox", "Amumu", "Ahri", "Ashe", "Annie"];
    let outro = ["Garen", "Maokai", "Aurelion Sol", "Jinx", "Alistar"];
    let level = (1 + segundo / 55).min(18);
    let mut jogadores = Vec::new();
    for (inimigos, nomes) in [(false, lado), (true, outro)] {
        for (i, (pos, champ)) in ROTAS.into_iter().zip(nomes).enumerate() {
            let time = if inimigos { "CHAOS" } else { "ORDER" };
            let mortos = if inimigos {
                (i == 1 && (310..322).contains(&segundo))
                    || ((i == 3 || i == 4) && (745..758).contains(&segundo))
                    || (i < 3 && (1250..1260).contains(&segundo))
            } else {
                (i == rota && (660..672).contains(&segundo))
                    || (i == 2 && (1220..1232).contains(&segundo))
            };
            let cs = if i == 4 {
                segundo / 70
            } else if inimigos {
                segundo / 11
            } else {
                segundo / 8
            };
            let mut itens = vec![json!({"itemID":3340,"count":1,"slot":6,"consumable":false})];
            if segundo > 35 {
                itens.push(json!({"itemID":1055,"count":1,"slot":0,"consumable":false}));
            }
            if segundo >= 700 && i == rota && !inimigos {
                itens.push(json!({"itemID":3026,"count":1,"slot":1,"consumable":false}));
            }
            let id = if inimigos {
                format!("Bruma{i}")
            } else {
                format!("Lume{i}")
            };
            jogadores.push(json!({"riotId":id,"team":time,"position":pos,"championName":champ,
                "isDead":mortos,"respawnTimer":if mortos { 9 } else { 0 },"level":level,
                "scores":{"kills":if inimigos && i == 2 {segundo/140} else {segundo/350},
                    "deaths":if inimigos {segundo/250} else {segundo/460},"assists":segundo/260,
                    "creepScore":cs,"wardScore":f64::from(segundo / if i == 4 {73} else {360})},
                "items":itens,"summonerSpells":{"summonerSpellOne":{"rawDisplayName":if i == 0 {"SummonerTeleport"} else {"SummonerBarrier"}}}
            }));
        }
    }
    let mut eventos = Vec::new();
    let mut id = 0;
    let mut evento = |tempo: u32, mut e: serde_json::Value| {
        id += 1;
        if tempo <= segundo {
            e["EventID"] = json!(id);
            e["EventTime"] = json!(tempo);
            eventos.push(e);
        }
    };
    for (tempo, tipo) in [(320, "Air"), (640, "Earth"), (970, "Fire"), (1290, "Fire")] {
        evento(
            tempo,
            json!({"EventName":"DragonKill","DragonType":tipo,"KillerName":"Lume1","Stolen":"False"}),
        );
    }
    for (tempo, time) in [(496, "Lume1"), (498, "Bruma1"), (501, "Lume1")] {
        evento(tempo, json!({"EventName":"HordeKill","KillerName":time}));
    }
    for tempo in [231, 376, 545, 662, 780, 950, 1130, 1330, 1580] {
        evento(
            tempo,
            json!({"EventName":"ChampionKill","KillerName":format!("Lume{}", (rota+1)%5),
            "VictimName":"Bruma2","Assisters":[format!("Lume{rota}")]}),
        );
    }
    for (i, tempo) in [640, 770, 890, 1090, 1240, 1530].into_iter().enumerate() {
        evento(
            tempo,
            json!({"EventName":"TurretKilled","TurretKilled":format!("Turret_TChaos_P{}_{}", if i>=4 {1} else {2}, i),"KillerName":"Lume2"}),
        );
    }
    evento(
        1210,
        json!({"EventName":"BaronKill","KillerName":"Bruma1","Stolen":"True"}),
    );
    serde_json::from_value(json!({
        "gameData":{"gameTime":t,"gameMode":"CLASSIC","mapNumber":11},
        "activePlayer":{"riotId":format!("Lume{rota}"),"level":level,"currentGold":if (180..205).contains(&segundo) {1600} else {420},
            "championStats":{"currentHealth":if (185..190).contains(&segundo) {220}
                else if (455..460).contains(&segundo) || (725..730).contains(&segundo) {320} else {940},
                "maxHealth":1000,"resourceValue":380,"resourceMax":600}},
        "allPlayers":jogadores,"events":{"Events":eventos}
    }))
}
