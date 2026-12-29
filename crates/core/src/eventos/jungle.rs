use super::{Contexto, Evento, Selecao};
use crate::dados::{Jogador, Rota};

#[derive(PartialEq)]
struct Amostra {
    nivel: u32,
    itens: Vec<(u32, u32, u32)>,
}

impl Amostra {
    fn de(jogador: &Jogador) -> Option<Self> {
        Some(Self {
            nivel: jogador.level?,
            // A assinatura recuperada compara três campos por item e a ordem da lista.
            itens: jogador
                .items
                .as_ref()?
                .iter()
                .map(|i| (i.id != 0).then_some((i.id, i.count?, i.slot?)))
                .collect::<Option<_>>()?,
        })
    }
}

#[derive(Default)]
pub(super) struct Jungle {
    nome: Option<String>,
    base: Option<Amostra>,
    anterior_jungle: bool,
    anterior_morto: Option<bool>,
    avisou_morte: bool,
    primeiro: bool,
    segundo: bool,
    ultimo_gank: Option<f64>,
    ultimo_avistamento: Option<f64>,
    iniciou: Option<f64>,
}

impl Jungle {
    pub(super) fn avaliar(&mut self, c: &Contexto<'_>, intervalo: u32, saida: &mut Vec<Evento>) {
        let inicio = *self.iniciou.get_or_insert(c.tempo);
        let Some(rota) = c.rota else {
            self.anterior_jungle = false;
            return;
        };
        let alvo = c
            .snap
            .inimigos(c.local)
            .find(|j| {
                self.nome
                    .as_ref()
                    .is_some_and(|id| j.identificador().as_ref() == Some(id))
            })
            .or_else(|| {
                let mut candidatos = c
                    .snap
                    .inimigos(c.local)
                    .filter(|j| j.rota() == Some(Rota::Selva));
                let alvo = candidatos.next()?;
                candidatos.next().is_none().then_some(alvo)
            });
        let Some(alvo) = alvo else {
            self.anterior_jungle = false;
            return;
        };
        let Some(morto) = alvo.is_dead else {
            return;
        };
        if let Some(nome) = alvo.identificador()
            && self.nome.as_ref() != Some(&nome)
        {
            *self = Self {
                nome: Some(nome),
                iniciou: Some(inicio),
                ..Self::default()
            };
        }
        let era_morto = self.anterior_morto.replace(morto);
        let pode_alertar = c.local.is_dead == Some(false) && rota != Rota::Selva;
        if morto {
            self.anterior_jungle = false;
            if c.base {
                self.avisou_morte = true;
            } else if pode_alertar
                && !self.avisou_morte
                && c.tempo <= 480.0
                && let Some(respawn) = alvo.respawn_timer.filter(|r| r.is_finite() && *r >= 1.0)
            {
                self.avisou_morte = true;
                saida.push(Evento::grupo(
                    "jungle",
                    "jungle.aggressive_dead",
                    c.tempo,
                    respawn.min(6.0),
                ));
            }
        } else {
            self.avisou_morte = false;
            if c.tempo < 900.0 {
                self.avistar(c, alvo, era_morto, inicio, intervalo, saida);
            }
        }
        self.ganks(c, alvo, pode_alertar && !morto, saida);
    }

    fn avistar(
        &mut self,
        c: &Contexto<'_>,
        alvo: &Jogador,
        era_morto: Option<bool>,
        inicio: f64,
        intervalo: u32,
        saida: &mut Vec<Evento>,
    ) {
        let Some(amostra) = Amostra::de(alvo) else {
            return;
        };
        let na_selva = alvo.rota() == Some(Rota::Selva);
        let condicao = self.base.as_ref().is_some_and(|anterior| {
            if na_selva && !self.anterior_jungle {
                self.ultimo_avistamento.is_none()
                    && c.tempo - inicio >= 5.0
                    && era_morto != Some(true)
            } else {
                *anterior != amostra
            }
        });
        if self.base.is_some() || na_selva {
            self.base = Some(amostra);
        }
        self.anterior_jungle = na_selva;
        if condicao
            && !c.base
            && self
                .ultimo_avistamento
                .is_none_or(|t| c.tempo - t >= f64::from(intervalo.max(1)))
        {
            self.ultimo_avistamento = Some(c.tempo);
            let mut evento = Evento::grupo("jungle", "jungle.spotted", c.tempo, 6.0);
            evento.selecao = Some(Selecao::Variantes {
                grupo: "jungle.spotted".into(),
                numeros: &[3, 4, 5, 6],
            });
            saida.push(evento);
        }
    }

    fn ganks(&mut self, c: &Contexto<'_>, alvo: &Jogador, liberado: bool, saida: &mut Vec<Evento>) {
        if c.tempo > 1200.0 {
            return;
        }
        if self.ultimo_gank.is_some_and(|t| c.tempo - t >= 120.0) {
            self.primeiro = false;
            self.segundo = false;
            self.ultimo_gank = None;
        }
        let primeiro = f64::from(c.metadados.obter(alvo).first_gank_secs.unwrap_or(195));
        let fases = [
            (
                primeiro - 30.0,
                primeiro,
                &mut self.primeiro,
                "jungle.gank_warning_1",
            ),
            (
                primeiro + 70.0,
                primeiro + 100.0,
                &mut self.segundo,
                "jungle.gank_warning_2",
            ),
        ];
        for (inicio, fim, flag, chave) in fases {
            if *flag || c.tempo < inicio {
                continue;
            }
            if c.tempo > fim || c.base {
                *flag = true;
            } else if liberado && self.ultimo_gank.is_none_or(|t| c.tempo - t > 30.0) {
                *flag = true;
                self.ultimo_gank = Some(c.tempo);
                saida.push(Evento::grupo(
                    "jungle",
                    chave,
                    c.tempo,
                    (fim - c.tempo + 1.0).min(8.0),
                ));
            }
        }
    }
}
