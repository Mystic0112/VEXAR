use rodio::Decoder;
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, Cursor, Read, Write},
    path::Path,
};
use vexar_core::{
    config::Config,
    eventos::Selecao,
    voz::{ErroVoz, Pacote, Vozes, carregar_campeoes},
};
use zip::{ZipWriter, write::SimpleFileOptions};

#[test]
fn todos_os_grupos_emitidos_constam_no_manifesto_padrao_local() {
    let config = Config::default();
    let caminho = config.pasta_vozes.join("padrao.pak");
    if !caminho.is_file() {
        eprintln!(
            "Pulando comparação com o pacote local ausente: {}",
            caminho.display()
        );
        return;
    }
    let padrao = Pacote::abrir(&caminho).unwrap();
    let vozes = Vozes::abrir(&config.pasta_vozes);
    // As regras guardam grupos literais, além das famílias dinâmicas de dragões e itens.
    let codigo = [
        include_str!("../src/eventos.rs"),
        include_str!("../src/eventos/objetivos.rs"),
        include_str!("../src/eventos/abates.rs"),
        include_str!("../src/eventos/jungle.rs"),
        include_str!("../src/eventos/tips.rs"),
        include_str!("../src/eventos/mental.rs"),
        include_str!("../src/eventos/build.rs"),
        include_str!("../src/eventos/visao.rs"),
        include_str!("../src/eventos/rota.rs"),
    ];
    let mut grupos = BTreeSet::new();
    for fonte in codigo {
        for literal in fonte.split('"').skip(1).step_by(2) {
            if [
                "objectives.",
                "build.",
                "kill.",
                "system.",
                "tips.",
                "jungle.",
                "mental.",
                "ward.",
                "minimap.",
                "coach_role.",
            ]
            .iter()
            .any(|prefixo| literal.starts_with(prefixo))
                && literal
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
            {
                grupos.insert(literal.to_string());
            }
        }
    }
    for lado in ["ally", "enemy"] {
        for tipo in [
            "generic", "infernal", "montanha", "oceano", "nuvem", "hextech", "chemtech",
        ] {
            grupos.insert(format!("objectives.dragon_{lado}_{tipo}"));
        }
    }
    let poderes = codigo[0]
        .split_once("const PODERES:")
        .unwrap()
        .1
        .split_once("];")
        .unwrap()
        .0;
    for slug in poderes.split('"').skip(1).step_by(2) {
        grupos.insert(format!("build.item_power.{slug}"));
    }
    for numero in 0..=100 {
        grupos.insert(format!("number.{numero}"));
    }
    assert!(grupos.len() > 170);
    for grupo in grupos {
        let selecao = Selecao::Grupo(grupo.clone());
        let candidatos = vozes.candidatos(&selecao, &[]);
        assert!(
            !candidatos.is_empty(),
            "Grupo sem áudio no pacote padrão: {grupo}"
        );
        assert!(
            candidatos
                .iter()
                .all(|chave| padrao.arquivo(chave).is_some())
        );
    }
    // Verificação exata dos índices dos grupos filtrados por condição.
    for (grupo, numeros) in [
        (
            "objectives.dragon_spawn_60_role",
            &[1, 2, 3, 4, 5, 6, 10, 11, 13, 14, 15, 17, 19, 20, 21][..],
        ),
        ("objectives.baron_spawn_30", &[4, 5, 6][..]),
        ("objectives.elder_spawn_30", &[4, 5, 6][..]),
        ("objectives.herald_spawn_60", &[1, 3][..]),
        ("objectives.herald_spawn_30", &[2][..]),
        ("objectives.baron_secured_stolen", &[2][..]),
        ("objectives.elder_ally_secured", &[1, 2, 3, 4, 5, 6][..]),
        ("objectives.elder_enemy_secured", &[1, 2, 3, 4, 6][..]),
        ("objectives.elder_ally_stolen", &[1, 2, 4][..]),
        ("objectives.elder_enemy_stolen", &[1, 2, 3, 4][..]),
        ("kill.first_kill", &[1, 2][..]),
        ("system.opening", &[2, 4][..]),
        ("objectives.ace_we_got", &[1, 3][..]),
    ] {
        for n in numeros {
            let chave = format!("{grupo}.{n}");
            assert!(padrao.arquivo(&chave).is_some(), "Chave ausente: {chave}");
        }
    }
}

#[test]
fn todos_os_campeoes_locais_resolvem_nome_slug_e_variantes() {
    let config = Config::default();
    let dados = config.pasta_dados.join("champions.json");
    let caminho = config.pasta_vozes.join("padrao.pak");
    if !caminho.is_file() || !dados.is_file() {
        eprintln!(
            "Pulando cobertura de campeões. Arquivos locais esperados: {}, {}",
            caminho.display(),
            dados.display()
        );
        return;
    }
    let campeoes = carregar_campeoes(&config.pasta_dados).unwrap();
    assert!(!campeoes.is_empty());
    let padrao = Pacote::abrir(&caminho).unwrap();
    let vozes = Vozes::abrir(&config.pasta_vozes);
    let mut ausentes = Vec::new();
    for campeao in &campeoes {
        for grupo in ["champion", "champion_tip", "enemy_tip", "mental.respawn"] {
            for nome in [
                &campeao.key,
                &campeao.name_pt,
                &campeao.name_en,
                &campeao.canonical,
            ] {
                let selecao = Selecao::Campeao {
                    grupo,
                    nome: nome.clone(),
                };
                let candidatos = vozes.candidatos(&selecao, &campeoes);
                if candidatos.is_empty()
                    || !candidatos
                        .iter()
                        .all(|chave| padrao.arquivo(chave).is_some())
                {
                    ausentes.push(format!("{grupo}: {nome}"));
                }
            }
        }
    }
    eprintln!(
        "Cobertura padrão: {} campeões, sem áudio: {ausentes:?}",
        campeoes.len()
    );
    assert!(ausentes.is_empty());
    assert_eq!(
        vozes.candidatos(
            &Selecao::Campeao {
                grupo: "mental.respawn",
                nome: "Aurelion Sol".into(),
            },
            &campeoes
        ),
        [
            "mental.respawn.1.aurelion_sol",
            "mental.respawn.2.aurelion_sol"
        ]
    );
}

#[test]
fn le_e_decodifica_os_tres_pacotes_locais_sem_dispositivo() {
    let config = Config::default();
    let caminho = config.pasta_vozes.join("padrao.pak");
    if !caminho.is_file() {
        eprintln!("Pulando a referência de fun ausente: {}", caminho.display());
    }
    let mut vozes = Vozes::abrir(&config.pasta_vozes);
    let referencia = caminho.is_file().then(|| Pacote::abrir(&caminho).unwrap());
    for nome in ["padrao", "roberta", "fun"] {
        let caminho = config.pasta_vozes.join(format!("{nome}.pak"));
        if !caminho.is_file() || (nome == "fun" && referencia.is_none()) {
            eprintln!(
                "Pulando pacote local sem arquivo ou referência: {}",
                caminho.display()
            );
            continue;
        }
        let pacote = (nome != "fun").then(|| Pacote::abrir(&caminho).unwrap());
        let base = pacote.as_ref().or(referencia.as_ref()).unwrap();
        let clipe = base
            .chaves()
            .filter_map(|chave| vozes.clipe(nome, chave))
            .find(|clipe| clipe.voz == nome)
            .expect("Pacote local sem fala própria");
        if nome == "fun" {
            assert_eq!(base.arquivo(&clipe.chave), Some(clipe.arquivo.as_str()));
        }
        let bytes = vozes.ler(&clipe).unwrap();
        assert!(
            Decoder::try_from(Cursor::new(bytes))
                .unwrap()
                .next()
                .is_some()
        );
        eprintln!("MP3 local lido e decodificado: {nome}");
    }
}

fn zip_local(pasta: &Path, id: &str, linhas: Option<serde_json::Value>, nomes: &[&str]) {
    let arquivo = File::create(pasta.join(format!("{id}.pak"))).unwrap();
    let mut zip = ZipWriter::new(arquivo);
    if let Some(linhas) = linhas {
        zip.start_file("manifest.json", SimpleFileOptions::default())
            .unwrap();
        serde_json::to_writer(&mut zip, &json!({"format": 1, "lines": linhas})).unwrap();
    }
    for nome in nomes {
        zip.start_file(
            *nome,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        if *nome == "grande.mp3" {
            io::copy(&mut io::repeat(0).take(8 * 1024 * 1024 + 1), &mut zip).unwrap();
        } else {
            zip.write_all(nome.as_bytes()).unwrap();
        }
    }
    zip.finish().unwrap();
}

#[test]
fn pacotes_sinteticos_fallback_antirrepeticao_e_limites() {
    let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    zip_local(
        pasta.path(),
        "padrao",
        Some(json!({
            "teste.grupo.1": {"files":["a.mp3"]}, "teste.grupo.2": {"files":["b.mp3"]},
            "teste.grande": {"files":["grande.mp3"]}
        })),
        &["a.mp3", "b.mp3", "grande.mp3"],
    );
    zip_local(
        pasta.path(),
        "roberta",
        Some(json!({
            "teste.grupo.1": {"files":["r.mp3"]}, "teste.reserva": {"files":["reserva.mp3"]}
        })),
        &["r.mp3", "reserva.mp3"],
    );
    zip_local(pasta.path(), "fun", None, &["a.mp3"]);
    let mut vozes = Vozes::abrir(pasta.path());
    assert_eq!(vozes.clipe("fun", "teste.grupo.1").unwrap().voz, "fun");
    assert_eq!(vozes.clipe("fun", "teste.grupo.2").unwrap().voz, "padrao");
    assert_eq!(
        vozes
            .resolver("fun", &Selecao::Grupo("teste.reserva".into()), &[])
            .unwrap()
            .voz,
        "roberta"
    );
    let grupo = Selecao::Grupo("teste.grupo".into());
    let primeiro = vozes.resolver("fun", &grupo, &[]).unwrap();
    assert_ne!(
        primeiro.chave,
        vozes.resolver("fun", &grupo, &[]).unwrap().chave
    );
    assert_eq!(vozes.ler(&primeiro).unwrap(), primeiro.arquivo.as_bytes());
    let grande = vozes.clipe("padrao", "teste.grande").unwrap();
    assert!(matches!(vozes.ler(&grande), Err(ErroVoz::Limite(_))));

    zip_local(
        pasta.path(),
        "invalido",
        Some(json!({
            "teste.caminho": {"files":["../a.mp3"]}
        })),
        &[],
    );
    assert!(matches!(
        Pacote::abrir(&pasta.path().join("invalido.pak")),
        Err(ErroVoz::Nome(_))
    ));
}

#[test]
fn sequencias_so_tocam_com_campeao_numero_e_fragmentos_completos() {
    use vexar_core::eventos::Detalhe;
    let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let nomes = [
        "tips.enemy_level6.2",
        "tips.enemy_level6.5",
        "champion.annie",
        "mental.enemy_spike.1",
        "mental.enemy_spike.2",
        "mental.enemy_spike.3",
        "number.14",
        "tips.level_ahead",
    ];
    let linhas: serde_json::Map<_, _> = nomes
        .iter()
        .map(|k| (k.to_string(), json!({"files":[format!("{k}.mp3")]})))
        .collect();
    let arquivos: Vec<_> = nomes.iter().map(|k| format!("{k}.mp3")).collect();
    zip_local(
        pasta.path(),
        "padrao",
        Some(linhas.into()),
        &arquivos.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    let mut vozes = Vozes::abrir(pasta.path());
    for (chave, detalhe, esperado) in [
        (
            "tips.enemy_level6.2",
            Detalhe::Nivel6Inimigo("Annie".into()),
            &[
                "tips.enemy_level6.2",
                "champion.annie",
                "tips.enemy_level6.5",
            ][..],
        ),
        (
            "mental.enemy_spike.1",
            Detalhe::PicoInimigo {
                campeao: "Annie".into(),
                minutos: 14,
            },
            &[
                "mental.enemy_spike.1",
                "champion.annie",
                "mental.enemy_spike.2",
                "number.14",
                "mental.enemy_spike.3",
            ][..],
        ),
        (
            "tips.level_ahead",
            Detalhe::Nivel(14),
            &["number.14", "tips.level_ahead"][..],
        ),
    ] {
        let principal = vozes.clipe("padrao", chave).unwrap();
        let clipes = vozes.sequencia(principal, &detalhe, &[]).unwrap();
        assert_eq!(
            clipes.iter().map(|c| c.chave.as_str()).collect::<Vec<_>>(),
            esperado
        );
    }
    let principal = vozes.clipe("padrao", "tips.enemy_level6.2").unwrap();
    assert!(matches!(
        vozes.sequencia(principal, &Detalhe::Nivel6Inimigo("Sem voz".into()), &[]),
        Err(ErroVoz::Ausente(_))
    ));
}

#[test]
fn clipes_locais_da_selecao_resolvem_rota_nomes_e_alternativa() {
    use vexar_core::eventos::{Detalhe, Fragmento};
    let config = Config::default();
    if !config.pasta_vozes.join("padrao.pak").is_file() {
        eprintln!("Pacote local ausente; clipes de seleção não conferidos.");
        return;
    }
    let campeoes = carregar_campeoes(&config.pasta_dados).unwrap_or_default();
    let mut vozes = Vozes::abrir(&config.pasta_vozes);
    for (chave, depois, esperado) in [
        (
            "champ_select.found_with_position",
            vec![Fragmento::Chave("lane.top")],
            &["champ_select.found_with_position", "lane.top"][..],
        ),
        (
            "champ_select.counter_pick",
            vec![
                Fragmento::Campeao("Aurelion Sol".into()),
                Fragmento::Chave("champ_select.counter_alt"),
                Fragmento::Campeao("Ashe".into()),
            ],
            &[
                "champ_select.counter_pick",
                "champion.aurelionsol",
                "champ_select.counter_alt",
                "champion.ashe",
            ][..],
        ),
    ] {
        let principal = vozes.clipe("padrao", chave).unwrap();
        let clipes = vozes
            .sequencia(
                principal,
                &Detalhe::Composto {
                    antes: vec![],
                    depois,
                },
                &campeoes,
            )
            .unwrap();
        assert_eq!(
            clipes.iter().map(|c| c.chave.as_str()).collect::<Vec<_>>(),
            esperado
        );
    }
}
