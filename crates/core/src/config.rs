use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
};
use thiserror::Error;

pub const CATEGORIAS: [(&str, &str); 13] = [
    ("objectives", "Objetivos"),
    ("kill", "Abates"),
    ("build", "Itens"),
    ("champion_tip", "Seu campeão"),
    ("enemy_tip", "Oponente"),
    ("mental", "Mental"),
    ("tips", "Dicas"),
    ("jungle", "Jungler inimigo"),
    ("minimap", "Mapa"),
    ("ward", "Visão"),
    ("coach_role", "Sua rota"),
    ("champ_select", "Seleção"),
    ("system", "Sistema"),
];
pub const VOZES: [&str; 3] = ["padrao", "roberta", "fun"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub ativo: bool,
    pub voz: String,
    pub volume: u8,
    pub categorias: BTreeMap<String, bool>,
    pub iniciar_com_windows: bool,
    pub minimizar_ao_fechar: bool,
    pub pasta_vozes: PathBuf,
    pub pasta_dados: PathBuf,
    pub lockfile_lcu: PathBuf,
    pub tempos: Tempos,
    pub cooldowns: Cooldowns,
    /// IDs dos itens finais do plano local, em qualquer ordem. Lista vazia desativa a conclusão.
    pub plano_build: Vec<u32>,
}

impl Default for Config {
    fn default() -> Self {
        let exe = env::current_exe().ok();
        let atual = env::current_dir().ok();
        Self::padrao_com_bases(exe.as_deref().and_then(Path::parent), atual.as_deref())
    }
}

impl Config {
    fn padrao_com_bases(executavel: Option<&Path>, atual: Option<&Path>) -> Self {
        Self {
            ativo: true,
            voz: "padrao".into(),
            volume: 70,
            categorias: CATEGORIAS
                .iter()
                .map(|(id, _)| (id.to_string(), true))
                .collect(),
            iniciar_com_windows: false,
            minimizar_ao_fechar: true,
            pasta_vozes: localizar_pasta("vozes", "ABSOL/voices", executavel, atual),
            pasta_dados: localizar_pasta("dados", "extraido", executavel, atual),
            lockfile_lcu: PathBuf::from("C:/Riot Games/League of Legends/lockfile"),
            tempos: Tempos::default(),
            cooldowns: Cooldowns::default(),
            plano_build: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tempos {
    pub dragao_spawn: u32,
    pub dragao_respawn: u32,
    pub vastilavas_spawn: u32,
    pub arauto_spawn: u32,
    pub baron_spawn: u32,
    pub baron_respawn: u32,
    pub elder_respawn: u32,
}

impl Default for Tempos {
    fn default() -> Self {
        // Suposições de patch. Validar os tempos em partida clássica no mapa 11.
        Self {
            dragao_spawn: 300,
            dragao_respawn: 300,
            vastilavas_spawn: 480,
            arauto_spawn: 900,
            baron_spawn: 1200,
            baron_respawn: 360,
            elder_respawn: 360,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cooldowns {
    pub intervalo_minimo: u32,
    /// Intervalo de spotted escolhido pelo VEXAR, em segundos.
    pub jungle_spotted: u32,
    pub por_categoria: BTreeMap<String, u32>,
}

impl Default for Cooldowns {
    fn default() -> Self {
        Self {
            intervalo_minimo: 2,
            jungle_spotted: 20,
            por_categoria: [
                ("objectives", 3),
                ("kill", 4),
                ("build", 8),
                ("champion_tip", 60),
                ("enemy_tip", 60),
                ("mental", 12),
                ("tips", 30),
                ("system", 2),
            ]
            .into_iter()
            .map(|(id, segundos)| (id.to_string(), segundos))
            .collect(),
        }
    }
}

fn localizar_pasta(
    nome: &str,
    legado: &str,
    executavel: Option<&Path>,
    atual: Option<&Path>,
) -> PathBuf {
    if let Some(portatil) = executavel.map(|base| base.join(nome))
        && portatil.is_dir()
    {
        return portatil;
    }
    buscar_pasta(legado, executavel, atual).unwrap_or_else(|| {
        executavel
            .or(atual)
            .unwrap_or_else(|| Path::new(""))
            .join(nome)
    })
}

fn buscar_pasta(nome: &str, executavel: Option<&Path>, atual: Option<&Path>) -> Option<PathBuf> {
    executavel
        .into_iter()
        .chain(atual)
        .flat_map(Path::ancestors)
        .map(|base| base.join(nome))
        .find(|pasta| pasta.is_dir())
}

#[derive(Debug, Error)]
pub enum ErroConfig {
    #[error("APPDATA indisponível. Abra o VEXAR em uma sessão de usuário do Windows.")]
    SemAppData,
    #[error("Falha ao acessar a configuração. Confira o caminho e as permissões.")]
    Io(#[from] io::Error),
    #[error("TOML inválido. Corrija o arquivo de configuração antes de salvar.")]
    Leitura(#[from] toml::de::Error),
    #[error("Falha ao gerar a configuração em TOML.")]
    Escrita(#[from] toml::ser::Error),
    #[error("Não foi possível identificar a pasta de configuração em {0}.")]
    PastaConfig(PathBuf),
    #[error("Escolha um volume entre 0 e 100.")]
    Volume,
    #[error("Voz desconhecida: {0}. Escolha padrao, roberta ou fun.")]
    Voz(String),
    #[error("Categoria desconhecida: {0}. Revise a configuração.")]
    Categoria(String),
    #[error("Use valores positivos para os tempos dos objetivos.")]
    Tempo,
    #[error("Informe até seis IDs distintos e positivos no plano de build.")]
    Plano,
}

pub fn caminho_padrao() -> Result<PathBuf, ErroConfig> {
    Ok(
        PathBuf::from(env::var_os("APPDATA").ok_or(ErroConfig::SemAppData)?)
            .join("Vexar")
            .join("config.toml"),
    )
}

impl Config {
    pub fn carregar(caminho: &Path) -> Result<Self, ErroConfig> {
        Self::carregar_com_padrao(caminho, Self::default())
    }

    fn carregar_com_padrao(caminho: &Path, padrao: Self) -> Result<Self, ErroConfig> {
        match fs::read_to_string(caminho) {
            Ok(dados) => {
                let mut config: Self = toml::from_str(&dados)?;
                config.validar()?;
                for (id, ligado) in padrao.categorias {
                    config.categorias.entry(id).or_insert(ligado);
                }
                for (id, segundos) in Cooldowns::default().por_categoria {
                    config.cooldowns.por_categoria.entry(id).or_insert(segundos);
                }
                config.resolver_caminhos(caminho)?;
                for (pasta, padrao) in [
                    (&mut config.pasta_vozes, padrao.pasta_vozes),
                    (&mut config.pasta_dados, padrao.pasta_dados),
                ] {
                    if !pasta.is_dir() && padrao.is_dir() {
                        *pasta = padrao;
                    }
                }
                Ok(config)
            }
            Err(erro) if erro.kind() == io::ErrorKind::NotFound => Ok(padrao),
            Err(erro) => Err(erro.into()),
        }
    }

    pub fn salvar(&self, caminho: &Path) -> Result<(), ErroConfig> {
        use std::io::Write;
        self.validar()?;
        // An invalid existing file must be repaired explicitly before replacement.
        Self::carregar(caminho)?;
        let pasta = caminho
            .parent()
            .filter(|pasta| !pasta.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(pasta)?;
        let mut temporario = tempfile::NamedTempFile::new_in(pasta)?;
        temporario.write_all(toml::to_string_pretty(self)?.as_bytes())?;
        temporario.as_file().sync_all()?;
        temporario.persist(caminho).map_err(|erro| erro.error)?;
        Ok(())
    }

    pub(crate) fn resolver_caminhos(&mut self, caminho: &Path) -> Result<(), ErroConfig> {
        let absoluto = std::path::absolute(caminho)?;
        let base = absoluto
            .parent()
            .ok_or(ErroConfig::PastaConfig(absoluto.clone()))?;
        for pasta in [
            &mut self.pasta_vozes,
            &mut self.pasta_dados,
            &mut self.lockfile_lcu,
        ] {
            if pasta.is_relative() {
                *pasta = base.join(&*pasta);
            }
        }
        Ok(())
    }

    pub fn validar(&self) -> Result<(), ErroConfig> {
        if self.volume > 100 {
            return Err(ErroConfig::Volume);
        }
        if !VOZES.contains(&self.voz.as_str()) {
            return Err(ErroConfig::Voz(self.voz.clone()));
        }
        for id in self
            .categorias
            .keys()
            .chain(self.cooldowns.por_categoria.keys())
        {
            if !CATEGORIAS.iter().any(|(categoria, _)| categoria == id) {
                return Err(ErroConfig::Categoria(id.clone()));
            }
        }
        let t = &self.tempos;
        if [
            t.dragao_spawn,
            t.dragao_respawn,
            t.vastilavas_spawn,
            t.arauto_spawn,
            t.baron_spawn,
            t.baron_respawn,
            t.elder_respawn,
        ]
        .contains(&0)
        {
            return Err(ErroConfig::Tempo);
        }
        if self.plano_build.len() > 6
            || self
                .plano_build
                .iter()
                .enumerate()
                .any(|(i, id)| *id == 0 || self.plano_build.iter().take(i).any(|outro| outro == id))
        {
            return Err(ErroConfig::Plano);
        }
        Ok(())
    }

    pub fn categoria_ligada(&self, id: &str) -> bool {
        self.categorias.get(id).copied().unwrap_or(true)
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn procura_dos_ancestrais_do_exe_antes_do_diretorio_atual() {
        let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let raiz_exe = pasta.path().join("instalacao");
        let exe = raiz_exe.join("bin/debug");
        let outro = pasta.path().join("outro");
        fs::create_dir_all(&exe).unwrap();
        fs::create_dir_all(raiz_exe.join("ABSOL/voices")).unwrap();
        fs::create_dir_all(outro.join("ABSOL/voices")).unwrap();
        fs::create_dir_all(outro.join("dados_vexar_fixture")).unwrap();
        assert_eq!(
            buscar_pasta("ABSOL/voices", Some(&exe), Some(&outro)),
            Some(raiz_exe.join("ABSOL/voices"))
        );
        assert_eq!(
            buscar_pasta("dados_vexar_fixture", Some(&exe), Some(&outro)),
            Some(outro.join("dados_vexar_fixture"))
        );
        assert_eq!(
            buscar_pasta("dados_inexistentes_teste", Some(&exe), Some(&outro)),
            None
        );
        let config = Config::default();
        assert!(config.pasta_vozes.is_absolute() && config.pasta_dados.is_absolute());
    }

    #[test]
    fn pastas_portateis_tem_prioridade_apenas_ao_lado_do_exe() {
        let pasta = tempfile::tempdir().unwrap();
        let raiz = pasta.path();
        let exe = raiz.join("bin");
        let atual = raiz.join("trabalho");
        for pasta in [raiz.join("vozes"), atual.join("dados"), exe.clone()] {
            fs::create_dir_all(pasta).unwrap();
        }

        let localizar = || Config::padrao_com_bases(Some(&exe), Some(&atual));
        let config = localizar();
        assert_eq!(config.pasta_vozes, exe.join("vozes"));
        assert_eq!(config.pasta_dados, exe.join("dados"));

        fs::create_dir_all(raiz.join("ABSOL/voices")).unwrap();
        fs::create_dir_all(atual.join("extraido")).unwrap();
        let config = localizar();
        assert_eq!(config.pasta_vozes, raiz.join("ABSOL/voices"));
        assert_eq!(config.pasta_dados, atual.join("extraido"));

        fs::create_dir(exe.join("vozes")).unwrap();
        fs::create_dir(exe.join("dados")).unwrap();
        let config = localizar();
        assert_eq!(config.pasta_vozes, exe.join("vozes"));
        assert_eq!(config.pasta_dados, exe.join("dados"));
    }

    #[test]
    fn substitui_pastas_configuradas_ausentes_se_o_padrao_existir() {
        let pasta = tempfile::tempdir().unwrap();
        let exe = pasta.path().join("instalacao");
        let base_config = pasta.path().join("preferencias");
        let caminho = base_config.join("config.toml");
        fs::create_dir_all(&exe).unwrap();
        fs::create_dir_all(base_config.join("legado_dados")).unwrap();
        fs::write(
            &caminho,
            "pasta_vozes = 'legado_vozes'\npasta_dados = 'legado_dados'",
        )
        .unwrap();
        let carregar = || {
            Config::carregar_com_padrao(&caminho, Config::padrao_com_bases(Some(&exe), None))
                .unwrap()
        };
        assert_eq!(carregar().pasta_vozes, base_config.join("legado_vozes"));

        fs::create_dir(exe.join("vozes")).unwrap();
        fs::create_dir(exe.join("dados")).unwrap();
        let config = carregar();
        assert_eq!(config.pasta_vozes, exe.join("vozes"));
        assert_eq!(config.pasta_dados, base_config.join("legado_dados"));

        fs::remove_dir(base_config.join("legado_dados")).unwrap();
        assert_eq!(carregar().pasta_dados, exe.join("dados"));
    }

    #[test]
    fn resolve_relativos_no_toml_preserva_invalido_e_troca_atomicamente() {
        let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let caminho = pasta.path().join("config.toml");
        fs::create_dir(pasta.path().join("vozes")).unwrap();
        fs::create_dir(pasta.path().join("dados")).unwrap();
        fs::write(&caminho, "pasta_vozes = 'vozes'\npasta_dados = 'dados'\nlockfile_lcu = 'lockfile'\n[ categorias ]\nkill = false").unwrap();
        let mut config = Config::carregar(&caminho).unwrap();
        assert_eq!(config.pasta_vozes, pasta.path().join("vozes"));
        assert_eq!(config.pasta_dados, pasta.path().join("dados"));
        assert_eq!(config.lockfile_lcu, pasta.path().join("lockfile"));
        assert!(!config.categoria_ligada("kill"));
        assert!(config.categoria_ligada("mental"));
        config.volume = 42;
        config.salvar(&caminho).unwrap();
        assert_eq!(Config::carregar(&caminho).unwrap(), config);
        fs::write(&caminho, "volume = [").unwrap();
        assert!(matches!(
            config.salvar(&caminho),
            Err(ErroConfig::Leitura(_))
        ));
        assert_eq!(fs::read_to_string(&caminho).unwrap(), "volume = [");
    }
}
