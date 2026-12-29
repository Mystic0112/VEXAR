use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};

slint::include_modules!();

/// Limite máximo de falas exibidas na lista, conforme contrato.
const MAX_FALAS: usize = 50;

/// Intervalo mínimo entre emissões de `Comando::DefinirVolume` durante arrasto.
const INTERVALO_VOLUME: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Conexao {
    #[default]
    Desconectado,
    ClienteAberto,
    EmPartida,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Categoria {
    pub id: String,
    pub nome: String,
    pub ligada: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fala {
    pub hora: String,
    pub categoria: String,
    pub texto: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EstadoUi {
    pub conexao: Conexao,
    pub tempo_jogo: String,
    pub campeao: String,
    pub ativo: bool,
    pub volume: u8,
    pub vozes: Vec<String>,
    pub voz: String,
    pub categorias: Vec<Categoria>,
    pub falas: Vec<Fala>,
    pub iniciar_com_windows: bool,
    pub minimizar_ao_fechar: bool,
    pub erro: Option<String>,
}

impl Default for EstadoUi {
    fn default() -> Self {
        Self {
            conexao: Conexao::Desconectado,
            tempo_jogo: String::new(),
            campeao: String::new(),
            ativo: false,
            volume: 80,
            vozes: Vec::new(),
            voz: String::new(),
            categorias: Vec::new(),
            falas: Vec::new(),
            iniciar_com_windows: false,
            minimizar_ao_fechar: true,
            erro: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comando {
    DefinirAtivo(bool),
    DefinirVolume(u8),
    DefinirVoz(String),
    TestarVoz,
    DefinirCategoria { id: String, ligada: bool },
    DefinirIniciarComWindows(bool),
    DefinirMinimizarAoFechar(bool),
    Sair,
}

/// Controla a limitação de taxa (throttle) de 100 ms e emissão final ao soltar o slider.
#[derive(Debug, Default)]
struct ControladorVolume {
    ultimo_emitido: Option<u8>,
    ultima_emissao: Option<Instant>,
}

impl ControladorVolume {
    fn sincronizar_externo(&mut self, valor: u8) {
        self.ultimo_emitido = Some(valor.min(100));
    }

    fn ao_arrastar(&mut self, valor: u8, agora: Instant) -> Option<u8> {
        let limitado = valor.min(100);
        if self.ultimo_emitido == Some(limitado) {
            return None;
        }
        let pode_emitir = match self.ultima_emissao {
            None => true,
            Some(anterior) => agora.saturating_duration_since(anterior) >= INTERVALO_VOLUME,
        };
        if pode_emitir {
            self.ultimo_emitido = Some(limitado);
            self.ultima_emissao = Some(agora);
            Some(limitado)
        } else {
            None
        }
    }

    fn ao_soltar(&mut self, valor: u8, agora: Instant) -> Option<u8> {
        let limitado = valor.min(100);
        if self.ultimo_emitido == Some(limitado) {
            return None;
        }
        self.ultimo_emitido = Some(limitado);
        self.ultima_emissao = Some(agora);
        Some(limitado)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum AtualizacaoCategorias {
    Manter,
    EmLugar,
    Recriar,
}

#[derive(Debug, PartialEq, Eq)]
struct PlanoAtualizacao {
    atualizar_slider_volume: bool,
    recriar_vozes: bool,
    categorias: AtualizacaoCategorias,
    recriar_falas: bool,
}

fn planejar_atualizacao(
    anterior_vozes: &[String],
    anterior_categorias: &[Categoria],
    anterior_falas: &[Fala],
    novo: &EstadoUi,
    falas_limitadas: &[Fala],
    volume_arrastando: bool,
) -> PlanoAtualizacao {
    let recriar_vozes = anterior_vozes != novo.vozes.as_slice();
    let recriar_falas = anterior_falas != falas_limitadas;

    let categorias = if anterior_categorias == novo.categorias.as_slice() {
        AtualizacaoCategorias::Manter
    } else if anterior_categorias.len() == novo.categorias.len()
        && anterior_categorias
            .iter()
            .zip(novo.categorias.iter())
            .all(|(a, b)| a.id == b.id && a.nome == b.nome)
    {
        AtualizacaoCategorias::EmLugar
    } else {
        AtualizacaoCategorias::Recriar
    };

    PlanoAtualizacao {
        atualizar_slider_volume: !volume_arrastando,
        recriar_vozes,
        categorias,
        recriar_falas,
    }
}

fn formatar_conexao(conexao: &Conexao, campeao: &str, tempo_jogo: &str) -> String {
    match conexao {
        Conexao::Desconectado => "Desconectado".to_string(),
        Conexao::ClienteAberto => "Cliente aberto".to_string(),
        Conexao::EmPartida => {
            let camp = campeao.trim();
            let tempo = tempo_jogo.trim();
            match (camp.is_empty(), tempo.is_empty()) {
                (false, false) => format!("Em partida · {camp} · {tempo}"),
                (false, true) => format!("Em partida · {camp}"),
                (true, false) => format!("Em partida · {tempo}"),
                (true, true) => "Em partida".to_string(),
            }
        }
    }
}

fn nivel_conexao(conexao: &Conexao) -> i32 {
    match conexao {
        Conexao::Desconectado => 0,
        Conexao::ClienteAberto => 1,
        Conexao::EmPartida => 2,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum AcaoFechar {
    Esconder,
    EmitirSair,
}

fn decidir_fechamento(minimizar_ao_fechar: bool) -> AcaoFechar {
    if minimizar_ao_fechar {
        AcaoFechar::Esconder
    } else {
        AcaoFechar::EmitirSair
    }
}

#[derive(Default)]
struct EstadoInterno {
    aplicando_estado: bool,
    minimizar_ao_fechar: bool,
    volume: ControladorVolume,
    ultimo_vozes: Vec<String>,
    ultimo_categorias: Vec<Categoria>,
    ultimo_falas: Vec<Fala>,
}

/// Dono da janela Slint; deve viver na thread principal.
pub struct Ui {
    janela: JanelaPrincipal,
    interno: Arc<Mutex<EstadoInterno>>,
}

/// Alça segura entre threads para atualizar e controlar a janela.
#[derive(Clone)]
pub struct Alca {
    janela: Weak<JanelaPrincipal>,
    interno: Arc<Mutex<EstadoInterno>>,
}

impl Ui {
    pub fn nova(ao_comando: impl Fn(Comando) + 'static) -> Result<Self, slint::PlatformError> {
        let janela = JanelaPrincipal::new()?;
        let interno = Arc::new(Mutex::new(EstadoInterno {
            minimizar_ao_fechar: true,
            ..EstadoInterno::default()
        }));

        let emitir: Arc<dyn Fn(Comando)> = Arc::new(ao_comando);

        {
            let interno = Arc::clone(&interno);
            let emitir = Arc::clone(&emitir);
            janela.on_ao_definir_ativo(move |ligado| {
                if interno.lock().map(|g| g.aplicando_estado).unwrap_or(false) {
                    return;
                }
                emitir(Comando::DefinirAtivo(ligado));
            });
        }

        {
            let interno = Arc::clone(&interno);
            let emitir = Arc::clone(&emitir);
            janela.on_ao_arrastar_volume(move |valor| {
                let Ok(mut guarda) = interno.lock() else {
                    return;
                };
                if guarda.aplicando_estado {
                    return;
                }
                let limitado = valor.clamp(0, 100) as u8;
                let enviar = guarda.volume.ao_arrastar(limitado, Instant::now());
                drop(guarda);
                if let Some(v) = enviar {
                    emitir(Comando::DefinirVolume(v));
                }
            });
        }

        {
            let interno = Arc::clone(&interno);
            let emitir = Arc::clone(&emitir);
            janela.on_ao_soltar_volume(move |valor| {
                let Ok(mut guarda) = interno.lock() else {
                    return;
                };
                if guarda.aplicando_estado {
                    return;
                }
                let limitado = valor.clamp(0, 100) as u8;
                let enviar = guarda.volume.ao_soltar(limitado, Instant::now());
                drop(guarda);
                if let Some(v) = enviar {
                    emitir(Comando::DefinirVolume(v));
                }
            });
        }

        {
            let interno = Arc::clone(&interno);
            let emitir = Arc::clone(&emitir);
            janela.on_ao_definir_voz(move |voz| {
                if interno.lock().map(|g| g.aplicando_estado).unwrap_or(false) {
                    return;
                }
                emitir(Comando::DefinirVoz(voz.to_string()));
            });
        }

        {
            let interno = Arc::clone(&interno);
            let emitir = Arc::clone(&emitir);
            janela.on_ao_testar_voz(move || {
                if interno.lock().map(|g| g.aplicando_estado).unwrap_or(false) {
                    return;
                }
                emitir(Comando::TestarVoz);
            });
        }

        {
            let interno = Arc::clone(&interno);
            let emitir = Arc::clone(&emitir);
            janela.on_ao_definir_categoria(move |id, ligada| {
                if interno.lock().map(|g| g.aplicando_estado).unwrap_or(false) {
                    return;
                }
                emitir(Comando::DefinirCategoria {
                    id: id.to_string(),
                    ligada,
                });
            });
        }

        {
            let interno = Arc::clone(&interno);
            let emitir = Arc::clone(&emitir);
            janela.on_ao_definir_iniciar_com_windows(move |ligado| {
                if interno.lock().map(|g| g.aplicando_estado).unwrap_or(false) {
                    return;
                }
                emitir(Comando::DefinirIniciarComWindows(ligado));
            });
        }

        {
            let interno = Arc::clone(&interno);
            let emitir = Arc::clone(&emitir);
            janela.on_ao_definir_minimizar_ao_fechar(move |ligado| {
                if interno.lock().map(|g| g.aplicando_estado).unwrap_or(false) {
                    return;
                }
                emitir(Comando::DefinirMinimizarAoFechar(ligado));
            });
        }

        {
            let interno = Arc::clone(&interno);
            let emitir = Arc::clone(&emitir);
            janela.window().on_close_requested(move || {
                let minimizar = interno
                    .lock()
                    .map(|g| g.minimizar_ao_fechar)
                    .unwrap_or(true);
                match decidir_fechamento(minimizar) {
                    AcaoFechar::Esconder => CloseRequestResponse::HideWindow,
                    AcaoFechar::EmitirSair => {
                        emitir(Comando::Sair);
                        CloseRequestResponse::HideWindow
                    }
                }
            });
        }

        Ok(Self { janela, interno })
    }

    pub fn alca(&self) -> Alca {
        Alca {
            janela: self.janela.as_weak(),
            interno: Arc::clone(&self.interno),
        }
    }

    pub fn executar(&self) -> Result<(), slint::PlatformError> {
        self.janela.show()?;
        slint::run_event_loop_until_quit()
    }
}

impl Alca {
    pub fn atualizar(&self, e: EstadoUi) {
        let janela_fraca = self.janela.clone();
        let interno = Arc::clone(&self.interno);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(janela) = janela_fraca.upgrade() else {
                return;
            };
            aplicar_estado(&janela, &interno, e);
        });
    }

    pub fn mostrar(&self) {
        let janela_fraca = self.janela.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(janela) = janela_fraca.upgrade() {
                let _ = janela.show();
            }
        });
    }

    pub fn esconder(&self) {
        let janela_fraca = self.janela.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(janela) = janela_fraca.upgrade() {
                let _ = janela.hide();
            }
        });
    }

    pub fn encerrar(&self) {
        let janela_fraca = self.janela.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(janela) = janela_fraca.upgrade() {
                let _ = janela.hide();
            }
            let _ = slint::quit_event_loop();
        });
    }
}

fn aplicar_estado(janela: &JanelaPrincipal, interno: &Mutex<EstadoInterno>, e: EstadoUi) {
    let Ok(mut guarda) = interno.lock() else {
        return;
    };
    guarda.aplicando_estado = true;

    let falas_limitadas: &[Fala] = if e.falas.len() > MAX_FALAS {
        &e.falas[..MAX_FALAS]
    } else {
        &e.falas
    };

    let arrastando = janela.get_volume_arrastando();
    let plano = planejar_atualizacao(
        &guarda.ultimo_vozes,
        &guarda.ultimo_categorias,
        &guarda.ultimo_falas,
        &e,
        falas_limitadas,
        arrastando,
    );

    let texto_conexao = formatar_conexao(&e.conexao, &e.campeao, &e.tempo_jogo);
    janela.set_texto_conexao(SharedString::from(texto_conexao));
    janela.set_nivel_conexao(nivel_conexao(&e.conexao));
    janela.set_ativo(e.ativo);

    let volume_clamped = e.volume.min(100);
    if plano.atualizar_slider_volume {
        janela.set_volume(i32::from(volume_clamped));
        guarda.volume.sincronizar_externo(volume_clamped);
    }

    if plano.recriar_vozes {
        let modelo = VecModel::from(
            e.vozes
                .iter()
                .map(|v| SharedString::from(v.as_str()))
                .collect::<Vec<_>>(),
        );
        janela.set_vozes(ModelRc::new(modelo));
        guarda.ultimo_vozes = e.vozes;
    }
    janela.set_voz(SharedString::from(e.voz));

    match plano.categorias {
        AtualizacaoCategorias::Manter => {}
        AtualizacaoCategorias::EmLugar => {
            let modelo_atual = janela.get_categorias();
            if let Some(vec_model) = modelo_atual
                .as_any()
                .downcast_ref::<VecModel<CategoriaUi>>()
            {
                for (i, cat) in e.categorias.iter().enumerate() {
                    if guarda.ultimo_categorias[i].ligada != cat.ligada {
                        vec_model.set_row_data(
                            i,
                            CategoriaUi {
                                id: SharedString::from(cat.id.as_str()),
                                nome: SharedString::from(cat.nome.as_str()),
                                ligada: cat.ligada,
                            },
                        );
                    }
                }
            } else {
                janela.set_categorias(criar_modelo_categorias(&e.categorias));
            }
            guarda.ultimo_categorias = e.categorias;
        }
        AtualizacaoCategorias::Recriar => {
            janela.set_categorias(criar_modelo_categorias(&e.categorias));
            guarda.ultimo_categorias = e.categorias;
        }
    }

    if plano.recriar_falas {
        let itens: Vec<FalaUi> = falas_limitadas
            .iter()
            .map(|f| FalaUi {
                hora: SharedString::from(f.hora.as_str()),
                categoria: SharedString::from(f.categoria.as_str()),
                texto: SharedString::from(f.texto.as_str()),
            })
            .collect();
        janela.set_falas(ModelRc::new(VecModel::from(itens)));
        guarda.ultimo_falas = falas_limitadas.to_vec();
    }

    janela.set_iniciar_com_windows(e.iniciar_com_windows);
    janela.set_minimizar_ao_fechar(e.minimizar_ao_fechar);
    guarda.minimizar_ao_fechar = e.minimizar_ao_fechar;

    let texto_erro = e
        .erro
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("");
    janela.set_erro(SharedString::from(texto_erro));

    guarda.aplicando_estado = false;
}

fn criar_modelo_categorias(categorias: &[Categoria]) -> ModelRc<CategoriaUi> {
    let itens: Vec<CategoriaUi> = categorias
        .iter()
        .map(|c| CategoriaUi {
            id: SharedString::from(c.id.as_str()),
            nome: SharedString::from(c.nome.as_str()),
            ligada: c.ligada,
        })
        .collect();
    ModelRc::new(VecModel::from(itens))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync_clone<T: Send + Sync + Clone>() {}
    fn assert_dados<T: Clone + std::fmt::Debug + PartialEq>() {}

    #[test]
    fn contratos_de_traits_publicos() {
        assert_send_sync_clone::<Alca>();
        assert_dados::<Conexao>();
        assert_dados::<Categoria>();
        assert_dados::<Fala>();
        assert_dados::<EstadoUi>();
        assert_dados::<Comando>();
    }

    #[test]
    fn formata_conexao_em_todos_os_estados() {
        assert_eq!(
            formatar_conexao(&Conexao::Desconectado, "Ahri", "12:34"),
            "Desconectado"
        );
        assert_eq!(
            formatar_conexao(&Conexao::ClienteAberto, "Ahri", "12:34"),
            "Cliente aberto"
        );
        assert_eq!(
            formatar_conexao(&Conexao::EmPartida, "Ahri", "12:34"),
            "Em partida · Ahri · 12:34"
        );
        assert_eq!(
            formatar_conexao(&Conexao::EmPartida, "Ahri", ""),
            "Em partida · Ahri"
        );
        assert_eq!(
            formatar_conexao(&Conexao::EmPartida, "", "05:10"),
            "Em partida · 05:10"
        );
        assert_eq!(formatar_conexao(&Conexao::EmPartida, "", ""), "Em partida");
    }

    #[test]
    fn volume_respeita_throttle_de_100ms_e_emite_ao_soltar() {
        let mut ctrl = ControladorVolume::default();
        let t0 = Instant::now();

        // Primeiro movimento emite imediatamente
        assert_eq!(ctrl.ao_arrastar(50, t0), Some(50));

        // Movimento dentro de 100 ms é suprimido
        assert_eq!(ctrl.ao_arrastar(55, t0 + Duration::from_millis(40)), None);
        assert_eq!(ctrl.ao_arrastar(60, t0 + Duration::from_millis(99)), None);

        // Após 100 ms emite novamente
        assert_eq!(
            ctrl.ao_arrastar(65, t0 + Duration::from_millis(100)),
            Some(65)
        );

        // Ao soltar dentro dos 100 ms seguintes, emite o valor final
        assert_eq!(
            ctrl.ao_soltar(72, t0 + Duration::from_millis(130)),
            Some(72)
        );

        // Soltar novamente com o mesmo valor não duplica
        assert_eq!(ctrl.ao_soltar(72, t0 + Duration::from_millis(140)), None);
    }

    #[test]
    fn volume_sincronizado_externamente_nao_gera_eco_e_limita_em_100() {
        let mut ctrl = ControladorVolume::default();
        let t0 = Instant::now();

        ctrl.sincronizar_externo(150);
        assert_eq!(ctrl.ao_arrastar(100, t0), None);
        assert_eq!(ctrl.ao_soltar(100, t0), None);
        assert_eq!(ctrl.ao_soltar(90, t0), Some(90));
    }

    #[test]
    fn nao_recria_modelos_quando_conteudo_igual_e_nao_mexe_slider_arrastando() {
        let vozes = vec!["Voz A".to_string(), "Voz B".to_string()];
        let categorias = vec![Categoria {
            id: "objectives".to_string(),
            nome: "Objetivos".to_string(),
            ligada: true,
        }];
        let falas = vec![Fala {
            hora: "10:00".to_string(),
            categoria: "Objetivos".to_string(),
            texto: "Prepare visão no rio.".to_string(),
        }];

        let estado = EstadoUi {
            vozes: vozes.clone(),
            categorias: categorias.clone(),
            falas: falas.clone(),
            ..EstadoUi::default()
        };

        let plano = planejar_atualizacao(&vozes, &categorias, &falas, &estado, &falas, true);
        assert_eq!(
            plano,
            PlanoAtualizacao {
                atualizar_slider_volume: false,
                recriar_vozes: false,
                categorias: AtualizacaoCategorias::Manter,
                recriar_falas: false,
            }
        );
    }

    #[test]
    fn categoria_com_apenas_ligada_alterada_atualiza_em_lugar() {
        let antes = vec![Categoria {
            id: "kill".to_string(),
            nome: "Abates".to_string(),
            ligada: true,
        }];
        let depois = vec![Categoria {
            id: "kill".to_string(),
            nome: "Abates".to_string(),
            ligada: false,
        }];
        let estado = EstadoUi {
            categorias: depois,
            ..EstadoUi::default()
        };

        let plano = planejar_atualizacao(&[], &antes, &[], &estado, &[], false);
        assert_eq!(plano.categorias, AtualizacaoCategorias::EmLugar);
        assert!(plano.atualizar_slider_volume);
    }

    #[test]
    fn fechar_janela_obedece_minimizar_ao_fechar() {
        assert_eq!(decidir_fechamento(true), AcaoFechar::Esconder);
        assert_eq!(decidir_fechamento(false), AcaoFechar::EmitirSair);
    }
}
