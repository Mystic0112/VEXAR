use super::{Contexto, Evento, Selecao};
use crate::dados::{Rota, normalizar};

#[derive(Default)]
pub(super) struct Visao {
    mapa: Option<f64>,
    ciclo: u32,
    base_ward: Option<(f64, f64)>,
    colocacao: u8,
    coaching: Option<f64>,
    dicas: u8,
    oracle: Option<f64>,
    nivel: Option<u32>,
}

impl Visao {
    pub(super) fn avaliar(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>) {
        let Some(rota) = c.rota else {
            return;
        };
        if c.local.is_dead == Some(false) {
            self.mapa(c, rota, saida);
        }
        let suporte = rota == Rota::Suporte;
        let colocou = self.colocacao(c, suporte, saida);
        if suporte {
            let referencia = *self.coaching.get_or_insert(c.tempo);
            if !colocou && self.dicas < 6 && c.tempo - referencia >= 180.0 {
                self.coaching = Some(c.tempo);
                self.dicas += 1;
                escolha(
                    saida,
                    c,
                    "ward.pick_ward_coaching",
                    &[1, 2, 3, 4, 5, 6, 7, 8, 9],
                );
            }
        }
        let Some(itens) = &c.local.items else {
            return;
        };
        if itens.iter().any(|i| i.id == 0) {
            return;
        }
        let amarelo = itens.iter().any(|i| i.id == 3340);
        let atualizado = itens.iter().any(|i| matches!(i.id, 3363 | 3364));
        if rota == Rota::Selva
            && c.tempo >= 180.0
            && !atualizado
            && self.oracle.is_none_or(|t| c.tempo - t >= 180.0)
        {
            let meta = c.metadados.obter(c.local);
            let lee = normalizar(c.local.nome_campeao()) == "leesin";
            let chave = if lee {
                if self.oracle.is_some() || !amarelo {
                    return;
                }
                "ward.pick_lee_sin_keep_yellow"
            } else if meta.tem_tag("VISION_ASSASSIN_JUNGLER") {
                "ward.pick_assassin_jg_oracle"
            } else if meta.tem_tag("STEALTH_JUNGLER") {
                "ward.pick_stealth_jg_oracle"
            } else {
                "ward.pick_jungle_oracle_early"
            };
            self.oracle = Some(c.tempo);
            saida.push(Evento::grupo("ward", chave, c.tempo, 10.0));
        }
        if amarelo
            && !atualizado
            && rota != Rota::Selva
            && let Some(nivel) = c.local.level.filter(|n| (9..=18).contains(n))
            && self.nivel.is_none_or(|n| nivel > n)
        {
            self.nivel = Some(nivel);
            let grupo = match rota {
                Rota::Meio => "ward.pick_upgrade_mid",
                Rota::Atirador => "ward.pick_upgrade_adc",
                _ => "ward.pick_upgrade_red",
            };
            let pool = match nivel {
                9..=11 => &[1, 2, 3],
                12..=14 => &[4, 5, 6],
                _ => &[7, 8, 9],
            };
            escolha(saida, c, grupo, pool);
        }
    }

    fn mapa(&mut self, c: &Contexto<'_>, rota: Rota, saida: &mut Vec<Evento>) {
        let intervalo = match c.tempo {
            ..300.0 => 30.0,
            ..600.0 => 35.0,
            ..900.0 => 40.0,
            ..1500.0 => 50.0,
            _ => 60.0,
        };
        if c.tempo < 40.0 || self.mapa.is_some_and(|t| c.tempo - t < intervalo) {
            return;
        }
        self.mapa = Some(c.tempo);
        if c.base {
            return;
        }
        self.ciclo = (self.ciclo + 1) % 5;
        let chave = match (self.ciclo, rota) {
            (0, Rota::Selva) => "minimap.pick_long_jg",
            (0, _) => "minimap.pick_long",
            _ => "minimap.pick_short",
        };
        saida.push(Evento::grupo("minimap", chave, c.tempo, 6.0));
    }

    fn colocacao(&mut self, c: &Contexto<'_>, suporte: bool, saida: &mut Vec<Evento>) -> bool {
        let Some(score) = c
            .local
            .scores
            .ward_score
            .filter(|s| s.is_finite() && *s >= 0.0)
        else {
            return false;
        };
        if c.tempo < 180.0 {
            return false;
        }
        let (base, t) = *self.base_ward.get_or_insert((score, c.tempo));
        if score - base >= 0.5 {
            self.base_ward = Some((score, c.tempo));
            return false;
        }
        let (intervalo, limite) = if suporte { (120.0, 5) } else { (240.0, 3) };
        if c.tempo - t < intervalo || self.colocacao >= limite {
            return false;
        }
        self.base_ward = Some((base, c.tempo));
        self.colocacao += 1;
        if suporte {
            escolha(saida, c, "ward.pick_place_support", &[1, 4, 5, 6, 7, 8]);
        } else {
            escolha(saida, c, "ward.pick_place", &[1, 3, 4]);
        }
        true
    }
}

fn escolha(saida: &mut Vec<Evento>, c: &Contexto<'_>, grupo: &str, numeros: &'static [u8]) {
    let mut fala = Evento::grupo("ward", grupo, c.tempo, 10.0);
    fala.selecao = Some(Selecao::Variantes {
        grupo: grupo.into(),
        numeros,
    });
    saida.push(fala);
}
