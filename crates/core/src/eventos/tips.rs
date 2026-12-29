use super::{Contexto, Detalhe, Evento, Selecao};
use crate::dados::Rota;

#[derive(Default)]
pub(super) struct Tips {
    nivel6: bool,
    nivel6_inimigo: bool,
    na_frente: bool,
    atras: bool,
    nivel_avaliado: f64,
    cs10: bool,
    cs_periodico: f64,
}

impl Tips {
    pub(super) fn avaliar(&mut self, c: &Contexto<'_>, saida: &mut Vec<Evento>) {
        let Some(rota) = c.rota else {
            return;
        };
        let inimigo = c.snap.oponente(c.local);
        let nivel_inimigo = inimigo.and_then(|i| i.level);
        if let Some(nivel) = c.local.level {
            if !self.nivel6_inimigo
                && nivel < 6
                && c.tempo <= 600.0
                && !matches!(rota, Rota::Selva | Rota::Suporte)
                && let Some(inimigo) = inimigo.filter(|i| i.level.is_some_and(|n| n >= 6))
            {
                self.nivel6_inimigo = true;
                let mut aviso = Evento::grupo("tips", "tips.enemy_level6", c.tempo, 10.0);
                aviso.selecao = Some(Selecao::Variantes {
                    grupo: "tips.enemy_level6".into(),
                    numeros: &[1, 2, 3],
                });
                aviso.detalhe = Detalhe::Nivel6Inimigo(inimigo.nome_campeao().into());
                saida.push(aviso);
            }
            if !self.nivel6 && nivel >= 6 {
                self.nivel6 = true;
                if rota == Rota::Selva || nivel_inimigo.is_some_and(|n| n < 6) {
                    let chave = if rota == Rota::Selva {
                        "tips.level6_jungle"
                    } else {
                        "tips.level6_first"
                    };
                    saida.push(Evento::grupo("tips", chave, c.tempo, 10.0));
                }
            }
            if rota != Rota::Suporte && c.tempo > 150.0 && c.tempo - self.nivel_avaliado >= 150.0 {
                self.nivel_avaliado = c.tempo;
                let referencia = if let Some(inimigo) = inimigo {
                    inimigo.level.map(f64::from)
                } else {
                    let niveis: Vec<_> = c
                        .snap
                        .inimigos(c.local)
                        .map(|i| i.level.map(f64::from))
                        .collect();
                    if niveis.is_empty() || niveis.iter().any(Option::is_none) {
                        None
                    } else {
                        Some(niveis.iter().flatten().sum::<f64>() / niveis.len() as f64)
                    }
                };
                if let Some(dif) = referencia.map(|n| f64::from(nivel) - n) {
                    let (chave, flag) = if dif >= 3.0 {
                        ("tips.level_ahead", &mut self.na_frente)
                    } else {
                        ("tips.level_behind", &mut self.atras)
                    };
                    if dif.abs() >= 3.0 && !*flag {
                        *flag = true;
                        let mut aviso = Evento::grupo("tips", chave, c.tempo, 12.0);
                        aviso.detalhe = Detalhe::Nivel(dif.abs().floor() as u32);
                        saida.push(aviso);
                    }
                }
            }
        }
        if rota != Rota::Suporte {
            self.farm(c, rota == Rota::Selva, saida);
        }
    }

    fn farm(&mut self, c: &Contexto<'_>, selva: bool, saida: &mut Vec<Evento>) {
        let aos10 = !self.cs10 && (600.0..640.0).contains(&c.tempo);
        let periodico = c.tempo > 900.0 && c.tempo < 2100.0 && c.tempo - self.cs_periodico >= 300.0;
        if !aos10 && !periodico {
            return;
        }
        let s = &c.local.scores;
        let Some(cs) = s.creep_score else {
            if c.base {
                if aos10 {
                    self.cs10 = true;
                }
                if periodico {
                    self.cs_periodico = c.tempo;
                }
            }
            return;
        };
        let cs = (f64::from(cs) * 60.0 / c.tempo).round() as u32;
        let chave = match (selva, aos10, cs) {
            (true, true, 6..) => "tips.jungle_cs_at_10_great",
            (true, true, 4..=5) => "tips.jungle_cs_at_10_ok",
            (true, true, _) => "tips.jungle_cs_at_10_low",
            (true, false, 6..) => "tips.jungle_cs_great",
            (true, false, 4..=5) => "tips.jungle_cs_ok",
            (true, false, _) => "tips.jungle_cs_low",
            (false, true, 8..) => "tips.cs_at_10_good",
            (false, true, 6..=7) => "tips.cs_at_10_ok",
            (false, true, _) => {
                let (Some(k), Some(a), Some(d)) = (s.kills, s.assists, s.deaths) else {
                    if c.base {
                        self.cs10 = true;
                    }
                    return;
                };
                if u64::from(k) + u64::from(a) >= 2 * u64::from(d.max(1)) {
                    "tips.cs_at_10_kda"
                } else {
                    "tips.cs_at_10_low"
                }
            }
            (false, false, 8..) => "tips.cs_per_min_great",
            (false, false, 6..=7) => "tips.cs_per_min_good",
            (false, false, _) => "tips.cs_per_min_low",
        };
        if aos10 {
            self.cs10 = true;
        } else {
            self.cs_periodico = c.tempo;
        }
        let mut aviso = Evento::grupo("tips", chave, c.tempo, 12.0);
        aviso.detalhe = Detalhe::Farm(cs);
        saida.push(aviso);
    }
}
