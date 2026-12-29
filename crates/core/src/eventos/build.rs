use super::{Detalhe, Evento, Fragmento, Selecao, poder};
use crate::{
    config::Config,
    dados::{Item, Jogador, Rota, Snapshot, normalizar},
    metadados::Metadados,
};

#[derive(Default)]
pub(super) struct Build {
    inicio: f64,
    starter: bool,
    bota: bool,
    primeiro: bool,
    ouro_aviso: Option<u32>,
    ouro_anterior: Option<f64>,
}

impl Build {
    pub(super) fn armar(&mut self, tempo: f64, ouro: Option<f64>) {
        self.ouro_anterior = ouro.filter(|g| g.is_finite());
        self.inicio = tempo;
        self.starter = tempo >= 30.0;
        self.bota = tempo >= 780.0;
        self.primeiro = tempo >= 15.0;
    }

    pub(super) fn avaliar(
        &mut self,
        snap: &Snapshot,
        jogador: &Jogador,
        previo: Option<&Jogador>,
        config: &Config,
        meta: &Metadados,
        saida: &mut Vec<Evento>,
    ) {
        let (Some(tempo), Some(rota), Some(itens)) =
            (snap.tempo(), jogador.rota(), jogador.items.as_ref())
        else {
            return;
        };
        if itens.iter().any(|i| i.id == 0) {
            return;
        }
        if !self.starter && (30.0..=60.0).contains(&tempo) && itens.iter().all(ignorar) {
            self.starter = true;
            saida.push(Evento::grupo("build", "build.no_starter_item", tempo, 8.0));
        }
        if !self.bota
            && tempo >= 780.0
            && !jogador.nome_campeao().is_empty()
            && normalizar(jogador.nome_campeao()) != "cassiopeia"
            && itens.iter().all(|i| {
                ignorar(i)
                    || poder(i.id).is_some()
                    || meta.item(i.id).and_then(|item| item.bota) == Some(false)
            })
        {
            self.bota = true;
            saida.push(Evento::grupo("build", "build.no_boots", tempo, 8.0));
        }
        let plano = &config.plano_build;
        let atuais = preenchidos(plano, itens);
        if !self.primeiro
            && (15.0..=600.0).contains(&tempo)
            && atuais == 0
            && let Some(slug) = plano.first().and_then(|id| chave_item(meta, *id))
        {
            self.primeiro = true;
            let mut evento = com_item("build.first_core_item", tempo, slug, true);
            evento.selecao = Some(Selecao::Variantes {
                grupo: "build.first_core_item".into(),
                numeros: if rota == Rota::Suporte {
                    &[1, 2, 3]
                } else {
                    &[4, 5, 6]
                },
            });
            saida.push(evento);
        }
        let Some(pendente) = plano.get(atuais).copied() else {
            return;
        };
        let Some(slug) = chave_item(meta, pendente) else {
            return;
        };
        if let Some(antes) = previo.and_then(|p| p.items.as_ref())
            && atuais > preenchidos(plano, antes)
        {
            if matches!(
                slug,
                "lembrete_mortal"
                    | "morellonomicon"
                    | "cota_de_espinhos"
                    | "espada_quimiopunk"
                    | "putrificador"
            ) && snap
                .inimigos(jogador)
                .filter(|i| meta.obter(i).tem_tag("HEALER"))
                .count()
                >= 2
            {
                // Subconjunto verificável localmente: plano explícito e duas fontes de cura catalogadas.
                saida.push(Evento::grupo(
                    "build",
                    "build.healer_counter_general",
                    tempo,
                    15.0,
                ));
            } else {
                saida.push(com_item("build.next_item", tempo, slug, false));
            }
        }
        if self.ouro_aviso != Some(pendente)
            && tempo >= 300.0
            && tempo > self.inicio
            && let Some(custo) = meta.item(pendente).and_then(|i| i.custo).filter(|&c| c > 0)
            && let Some(ouro) = snap.active_player.current_gold.filter(|g| g.is_finite())
            && let Some(antes) = previo.and_then(|p| p.items.as_ref())
            && let Some(ouro_antes) = self.ouro_anterior.replace(ouro)
        {
            if ouro.floor() >= f64::from(custo)
                && (ouro_antes.floor() < f64::from(custo) || atuais > preenchidos(plano, antes))
            {
                self.ouro_aviso = Some(pendente);
                saida.push(com_item("build.item_affordable", tempo, slug, false));
            }
        } else if let Some(ouro) = snap.active_player.current_gold.filter(|g| g.is_finite()) {
            self.ouro_anterior = Some(ouro);
        }
    }
}

fn ignorar(item: &Item) -> bool {
    item.consumable || matches!(item.id, 2055 | 3340 | 3363 | 3364)
}

fn preenchidos(plano: &[u32], itens: &[Item]) -> usize {
    plano
        .iter()
        .take_while(|id| itens.iter().any(|item| &item.id == *id))
        .count()
}

fn chave_item(meta: &Metadados, id: u32) -> Option<&str> {
    meta.item(id)
        .and_then(|item| item.chave_voz.as_deref())
        .filter(|slug| {
            !slug.is_empty()
                && slug
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
        .or_else(|| poder(id))
}

fn com_item(chave: &str, tempo: f64, slug: &str, antes: bool) -> Evento {
    let item = vec![Fragmento::Item(slug.into())];
    let (antes, depois) = if antes {
        (item, Vec::new())
    } else {
        (Vec::new(), item)
    };
    let mut evento = Evento::grupo("build", chave, tempo, 15.0);
    evento.detalhe = Detalhe::Composto { antes, depois };
    evento
}
