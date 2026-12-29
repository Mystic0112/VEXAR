//! Regras puras: nenhuma leitura, relógio de parede ou dependência de áudio.
mod abates;
mod build;
mod jungle;
mod mental;
mod objetivos;
mod rota;
mod tips;
mod visao;

use crate::{
    config::Config,
    dados::{Jogador, Registro, Rota, Snapshot},
    metadados::Metadados,
};
pub use objetivos::{Momento, Objetivo};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub enum Selecao {
    Grupo(String),
    Variantes {
        grupo: String,
        numeros: &'static [u8],
    },
    Campeao {
        grupo: &'static str,
        nome: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Detalhe {
    Composto {
        antes: Vec<Fragmento>,
        depois: Vec<Fragmento>,
    },
    Nenhum,
    Nascimento {
        objetivo: Objetivo,
        momento: Momento,
    },
    Captura {
        objetivo: Objetivo,
        aliado: Option<bool>,
        roubado: Option<bool>,
        tipo: String,
    },
    Farm(u32),
    Nivel(u32),
    Nivel6Inimigo(String),
    PicoInimigo {
        campeao: String,
        minutos: u32,
    },
    Item {
        id: u32,
        nome: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fragmento {
    Numero(u32),
    Campeao(String),
    DicaInimigo(String),
    Chave(&'static str),
    Item(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Evento {
    pub categoria: &'static str,
    pub selecao: Option<Selecao>,
    pub detalhe: Detalhe,
    pub tempo: f64,
    pub ate: f64,
}

impl Evento {
    pub fn chave(&self) -> Option<&str> {
        match self.selecao.as_ref()? {
            Selecao::Grupo(chave) | Selecao::Variantes { grupo: chave, .. } => Some(chave),
            Selecao::Campeao { grupo, .. } => Some(grupo),
        }
    }

    pub(crate) fn grupo(
        categoria: &'static str,
        chave: impl Into<String>,
        tempo: f64,
        validade: f64,
    ) -> Self {
        Self {
            categoria,
            selecao: Some(Selecao::Grupo(chave.into())),
            detalhe: Detalhe::Nenhum,
            tempo,
            ate: tempo + validade,
        }
    }

    fn campeao(
        categoria: &'static str,
        grupo: &'static str,
        jogador: &Jogador,
        tempo: f64,
        validade: f64,
    ) -> Self {
        let nome = jogador
            .raw_champion_name
            .strip_prefix("game_character_displayname_")
            .filter(|nome| !nome.is_empty())
            .unwrap_or(&jogador.champion_name);
        Self {
            categoria,
            selecao: Some(Selecao::Campeao {
                grupo,
                nome: nome.into(),
            }),
            detalhe: Detalhe::Nenhum,
            tempo,
            ate: tempo + validade,
        }
    }
}

#[derive(Default)]
pub struct Motor {
    observado_desde: Option<f64>,
    plano_concluido: bool,
    ids_vistos: HashSet<u64>,
    metadados: Metadados,
    jungle: jungle::Jungle,
    mental: mental::Mental,
    tips: tips::Tips,
    visao: visao::Visao,
    rota: rota::CoachRota,
    combate: abates::Combate,
    build: build::Build,
}

impl Motor {
    pub(crate) fn metadados(&self) -> &Metadados {
        &self.metadados
    }

    pub fn com_metadados(metadados: Metadados) -> Self {
        Self {
            metadados,
            ..Self::default()
        }
    }

    pub(crate) fn reiniciar(&mut self) {
        let metadados = std::mem::take(&mut self.metadados);
        *self = Self::com_metadados(metadados);
    }

    fn coaching(
        &mut self,
        snap: &Snapshot,
        tempo: f64,
        base: bool,
        pico: bool,
        config: &Config,
        saida: &mut Vec<Evento>,
    ) {
        if !snap.classico()
            || snap
                .game_data
                .game_type
                .to_ascii_uppercase()
                .contains("PRACTICE")
        {
            return;
        }
        let Some(local) = snap.jogador() else {
            self.mental
                .consumir_reset(tempo, snap.active_player.current_gold);
            return;
        };
        let c = Contexto {
            snap,
            local,
            rota: local.rota(),
            tempo,
            base,
            metadados: &self.metadados,
        };
        let mut eventos = Vec::new();
        self.jungle
            .avaliar(&c, config.cooldowns.jungle_spotted, &mut eventos);
        self.mental.avaliar(&c, &mut eventos);
        self.visao.avaliar(&c, &mut eventos);
        self.rota.avaliar(&c, &mut eventos);
        if base || !pico {
            self.tips.avaliar(&c, &mut eventos);
        }
        if !base {
            saida.extend(eventos);
        }
    }

    /// O primeiro snapshot depois da conexão serve de base para registros já ocorridos.
    pub fn avaliar(
        &mut self,
        anterior: Option<&Snapshot>,
        atual: &Snapshot,
        config: &Config,
    ) -> Vec<Evento> {
        let Some(agora) = atual.tempo() else {
            return Vec::new();
        };
        let antes = anterior.and_then(Snapshot::tempo);
        let reiniciou = antes.is_some_and(|antes| agora < antes);
        let limite = antes.filter(|_| !reiniciou).unwrap_or(agora);
        if reiniciou || antes.is_none() || self.observado_desde.is_none() {
            self.reiniciar();
            self.observado_desde = Some(limite);
            let base = anterior.filter(|snapshot| !reiniciou && snapshot.tempo().is_some());
            self.ids_vistos.extend(
                base.into_iter()
                    .flat_map(|snapshot| &snapshot.events.events)
                    .filter_map(|registro| registro.id),
            );
            self.plano_concluido = !config.plano_build.is_empty()
                && base
                    .unwrap_or(atual)
                    .jogador()
                    .and_then(|j| j.items.as_ref())
                    .is_some_and(|itens| {
                        config
                            .plano_build
                            .iter()
                            .all(|id| itens.iter().any(|item| item.id == *id))
                    });
        }
        let inicio = self.observado_desde.unwrap_or(agora);
        let historico = historico(atual, agora);
        let mut saida = Vec::new();
        if antes.is_none() || reiniciou {
            self.build.armar(agora, atual.active_player.current_gold);
            if let Some(jogador) = atual.jogador() {
                self.combate.armar(atual, jogador, &historico);
            }
        }
        if (antes.is_none() || reiniciou) && !historico.iter().any(|r| r.nome == "GameEnd") {
            self.coaching(atual, agora, true, false, config, &mut saida);
        }

        if (antes.is_none() || reiniciou) && agora <= 15.0 {
            let mut abertura = Evento::grupo("system", "system.opening", agora, 18.0);
            abertura.selecao = Some(Selecao::Variantes {
                grupo: "system.opening".into(),
                numeros: &[2, 4],
            });
            saida.push(abertura);
        }

        if !reiniciou && antes.is_some() {
            let anterior = anterior.filter(|snapshot| snapshot.tempo().is_some());
            let novos: Vec<_> = historico
                .iter()
                .copied()
                .filter(|r| {
                    let tempo = r.tempo.unwrap_or_default();
                    r.id.map_or(tempo > limite, |id| {
                        tempo >= inicio && !self.ids_vistos.contains(&id)
                    })
                })
                .collect();
            let fim = historico.iter().any(|r| r.nome == "GameEnd");
            if atual.classico() {
                objetivos::avaliar(&mut saida, atual, &historico, &novos, config, limite, agora);
            }
            for &r in &novos {
                let chave = match (r.nome.as_str(), r.result.to_ascii_lowercase().as_str()) {
                    ("GameEnd", "win") => "system.win",
                    ("GameEnd", "lose" | "loss") => "system.loss",
                    _ => continue,
                };
                saida.push(Evento::grupo(
                    "system",
                    chave,
                    r.tempo.unwrap_or(agora),
                    30.0,
                ));
            }
            if let Some(jogador) = atual.jogador() {
                let previo = anterior.and_then(Snapshot::jogador);
                let janela = Janela {
                    antes: limite,
                    agora,
                    inicio,
                    nivel2: self.combate.nivel2(atual, jogador, &novos),
                };
                let marco = saida.len();
                abates::avaliar(
                    &mut saida, atual, jogador, previo, &historico, &novos, janela,
                );
                self.combate.avaliar(atual, &novos, &mut saida, marco);
                if !fim {
                    self.itens(&mut saida, config, jogador, previo, agora);
                    if atual.classico()
                        && !atual
                            .game_data
                            .game_type
                            .to_ascii_uppercase()
                            .contains("PRACTICE")
                    {
                        self.build.avaliar(
                            atual,
                            jogador,
                            previo,
                            config,
                            &self.metadados,
                            &mut saida,
                        );
                    }
                    if !em_pico(&saida, &historico, agora) {
                        dicas_campeoes(&mut saida, atual, jogador, janela);
                    }
                }
            }
            if !fim {
                let pico = em_pico(&saida, &historico, agora);
                self.coaching(atual, agora, false, pico, config, &mut saida);
            }
        }

        self.ids_vistos
            .extend(historico.iter().filter_map(|r| r.id));
        saida.retain(|evento| evento.ate > agora);
        saida
    }

    fn itens(
        &mut self,
        saida: &mut Vec<Evento>,
        config: &Config,
        jogador: &Jogador,
        previo: Option<&Jogador>,
        tempo: f64,
    ) {
        let (Some(atuais), Some(anteriores)) = (
            jogador.items.as_ref(),
            previo.and_then(|j| j.items.as_ref()),
        ) else {
            return;
        };
        for item in atuais {
            if item.consumable || item.id == 0 || anteriores.iter().any(|i| i.id == item.id) {
                continue;
            }
            let chave = poder(item.id)
                .map(|slug| format!("build.item_power.{slug}"))
                .or_else(|| {
                    config
                        .plano_build
                        .contains(&item.id)
                        .then(|| "build.item_acquired".into())
                });
            if let Some(chave) = chave {
                let mut evento = Evento::grupo("build", chave, tempo, 20.0);
                evento.detalhe = Detalhe::Item {
                    id: item.id,
                    nome: item.display_name.clone(),
                };
                saida.push(evento);
            }
        }
        if !self.plano_concluido
            && !config.plano_build.is_empty()
            && config
                .plano_build
                .iter()
                .all(|id| atuais.iter().any(|i| &i.id == id))
        {
            self.plano_concluido = true;
            saida.push(Evento::grupo("build", "build.complete", tempo, 25.0));
        }
    }
}

struct Contexto<'a> {
    snap: &'a Snapshot,
    local: &'a Jogador,
    rota: Option<Rota>,
    tempo: f64,
    base: bool,
    metadados: &'a Metadados,
}

#[derive(Clone, Copy)]
struct Janela {
    antes: f64,
    agora: f64,
    inicio: f64,
    nivel2: Option<f64>,
}

fn historico(atual: &Snapshot, agora: f64) -> Vec<&Registro> {
    let mut ids = HashSet::new();
    let mut registros: Vec<_> = atual
        .events
        .events
        .iter()
        .filter(|r| {
            r.tempo
                .is_some_and(|tempo| tempo.is_finite() && tempo >= 0.0 && tempo <= agora + 1.0)
                && r.id.is_none_or(|id| ids.insert(id))
        })
        .collect();
    registros.sort_by(|a, b| {
        a.tempo
            .unwrap_or_default()
            .total_cmp(&b.tempo.unwrap_or_default())
            .then_with(|| a.id.cmp(&b.id))
    });
    registros
}

fn cruzou(antes: f64, agora: f64, marco: f64) -> bool {
    antes < marco && agora >= marco
}

// IDs de itens completos identificáveis pelo inventário. Validar contra o patch em partida.
const PODERES: &[(u32, &str)] = &[
    (6676, "a_coletora"),
    (6675, "adaga_oscilante_navori"),
    (3026, "anjo_guardiao"),
    (6672, "assassina_de_kraken"),
    (3094, "canhao_fumegante"),
    (3139, "cimitarra_mercurial"),
    (3046, "dancarina_fantasma"),
    (3153, "espada_do_rei_destruido"),
    (3032, "flechatroz_de_yun_tal"),
    (3085, "furacao_de_runaan"),
    (3031, "gume_do_infinito"),
    (3036, "lembrancas_do_lorde_dominik"),
    (3033, "lembrete_mortal"),
    (6695, "presa_da_serpente"),
    (3072, "sedenta_por_sangue"),
    (3302, "terminus"),
];

fn poder(id: u32) -> Option<&'static str> {
    PODERES
        .iter()
        .find_map(|(item, chave)| (*item == id).then_some(*chave))
}

fn em_pico(saida: &[Evento], historico: &[&Registro], tempo: f64) -> bool {
    let pico = historico
        .iter()
        .rev()
        .take_while(|r| r.tempo.unwrap_or_default() > tempo - 18.0)
        .any(|r| {
            matches!(
                r.nome.as_str(),
                "ChampionKill"
                    | "DragonKill"
                    | "BaronKill"
                    | "HeraldKill"
                    | "HordeKill"
                    | "TurretKilled"
                    | "InhibKilled"
                    | "Multikill"
            )
        });
    pico || saida
        .iter()
        .any(|e| matches!(e.categoria, "objectives" | "kill"))
}

fn dicas_campeoes(saida: &mut Vec<Evento>, atual: &Snapshot, jogador: &Jogador, j: Janela) {
    if !atual.classico() || jogador.is_dead == Some(true) {
        return;
    }
    for (grupo, alvo, primeiro) in [
        ("champion_tip", Some(jogador), 95.0),
        ("enemy_tip", atual.oponente(jogador), 155.0),
    ] {
        let ultimo = primeiro + ((j.agora - primeiro) / 180.0).floor() * 180.0;
        if let Some(alvo) = alvo
            && ultimo >= primeiro
            && j.agora - ultimo < 6.0
            && cruzou(j.antes, j.agora, ultimo)
        {
            saida.push(Evento::campeao(grupo, grupo, alvo, j.agora, 8.0));
        }
    }
}
