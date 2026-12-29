#[path = "../examples/simular/partida.rs"]
mod partida;

use vexar_core::{
    config::Config,
    voz::{Vozes, carregar_campeoes},
};

#[test]
fn simula_trinta_minutos_de_cada_rota_com_fila_e_manifests() {
    let config = Config::default();
    let mut vozes = Vozes::abrir(&config.pasta_vozes);
    let local = config.pasta_vozes.join("padrao.pak").is_file();
    if !local {
        eprintln!("Pacote padrão ausente; pulando somente a validação de MP3.");
    }
    let campeoes = carregar_campeoes(&config.pasta_dados).unwrap_or_default();
    let rotas = partida::rotas(&config, local.then_some(&mut vozes), &campeoes).unwrap();
    assert_eq!(rotas.len(), 5);
    for (rota, totais) in rotas {
        let total: usize = totais.values().sum();
        assert!((20..=200).contains(&total), "{rota}: {totais:?}");
        assert!(totais.contains_key("minimap"));
        eprintln!("{rota}: {total} / 30 min {totais:?}");
    }
}
