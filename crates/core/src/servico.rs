use crate::{
    coach::{Coach, Relogio},
    config::{self, CATEGORIAS, Config, ErroConfig},
    dados::Campeao,
    eventos::{Detalhe, Evento, Motor, Selecao},
    lcu::{ClienteLcu, FonteLcu, LeituraLcu, Monitor},
    riot::{ClienteLive, ErroRiot, Fonte, Snapshot},
    selecao::{self, SelecaoLocal},
    voz::{ErroVoz, Player, RetornoAudio, Textos, Vozes, carregar_campeoes},
};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conexao {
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
pub struct Estado {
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

#[derive(Debug, Error)]
pub enum ErroServico {
    #[error("O serviço está indisponível. Reabra o VEXAR.")]
    Canal,
    #[error("O serviço foi interrompido. Reabra o VEXAR.")]
    Panico,
}

pub struct ServicoHandle {
    comandos: Sender<Comando>,
    estados: Receiver<Estado>,
    thread: Option<JoinHandle<()>>,
}

impl ServicoHandle {
    pub fn enviar(&self, comando: Comando) -> Result<(), ErroServico> {
        self.comandos.send(comando).map_err(|_| ErroServico::Canal)
    }

    pub fn estados(&self) -> &Receiver<Estado> {
        &self.estados
    }

    pub fn encerrar(mut self) -> Result<(), ErroServico> {
        let _ = self.enviar(Comando::Sair);
        self.juntar()
    }

    fn juntar(&mut self) -> Result<(), ErroServico> {
        self.thread.take().map_or(Ok(()), |thread| {
            thread.join().map_err(|_| ErroServico::Panico)
        })
    }
}

impl Drop for ServicoHandle {
    fn drop(&mut self) {
        if self.thread.is_some() {
            let _ = self.enviar(Comando::Sair);
            let _ = self.juntar();
        }
    }
}

pub fn iniciar(config: Config) -> ServicoHandle {
    abrir(
        config,
        config::caminho_padrao(),
        FonteSelecao::Local,
        || {
            ClienteLive::novo()
                .map(|cliente| Box::new(cliente) as Box<dyn Fonte>)
                .map_err(|erro| erro.to_string())
        },
    )
}

/// Injects the configuration path and the snapshot source for offline fixtures.
pub fn iniciar_com_fonte(
    config: Config,
    caminho: PathBuf,
    fonte: impl Fonte + 'static,
) -> ServicoHandle {
    abrir(config, Ok(caminho), FonteSelecao::Inativa, || {
        Ok(Box::new(fonte))
    })
}

pub fn iniciar_com_fontes(
    config: Config,
    caminho: PathBuf,
    live: impl Fonte + 'static,
    lcu: impl FonteLcu + 'static,
) -> ServicoHandle {
    abrir(
        config,
        Ok(caminho),
        FonteSelecao::Injetada(Box::new(lcu)),
        || Ok(Box::new(live)),
    )
}

enum FonteSelecao {
    Local,
    Inativa,
    Injetada(Box<dyn FonteLcu>),
}

impl FonteSelecao {
    fn monitorar(self, lockfile: PathBuf) -> Option<Monitor> {
        let fonte: Box<dyn FonteLcu> = match self {
            Self::Local => Box::new(ClienteLcu::novo(lockfile)?),
            Self::Inativa => return None,
            Self::Injetada(fonte) => fonte,
        };
        Monitor::novo(fonte).ok()
    }
}

fn abrir(
    mut config: Config,
    caminho: Result<PathBuf, ErroConfig>,
    lcu: FonteSelecao,
    fonte: impl FnOnce() -> Result<Box<dyn Fonte>, String> + Send + 'static,
) -> ServicoHandle {
    let (comandos, entrada) = mpsc::channel();
    let (saida, estados) = mpsc::channel();
    let mut inicial = estado_inicial(&config);
    let canal = saida.clone();
    let thread = match thread::Builder::new()
        .name("vexar-servico".into())
        .spawn(move || {
            let valida = if let Ok(caminho) = &caminho {
                config.resolver_caminhos(caminho)
            } else {
                Ok(())
            };
            match valida
                .and_then(|()| config.validar())
                .map_err(|e| e.to_string())
                .and_then(|()| fonte())
            {
                Ok(fonte) => {
                    let monitor = lcu.monitorar(config.lockfile_lcu.clone());
                    Servico::novo(config, caminho).executar(fonte, monitor, entrada, saida);
                }
                Err(erro) => {
                    let mut estado = estado_inicial(&config);
                    estado.erro = Some(erro);
                    let _ = saida.send(estado);
                }
            }
        }) {
        Ok(thread) => Some(thread),
        Err(_) => {
            inicial.erro = Some("Falha ao iniciar o serviço. Reabra o VEXAR.".into());
            let _ = canal.send(inicial);
            None
        }
    };
    ServicoHandle {
        comandos,
        estados,
        thread,
    }
}

fn estado_inicial(config: &Config) -> Estado {
    let mut estado = Estado {
        conexao: Conexao::Desconectado,
        tempo_jogo: "00:00".into(),
        campeao: String::new(),
        ativo: config.ativo,
        volume: config.volume,
        voz: config.voz.clone(),
        vozes: Vec::new(),
        categorias: Vec::new(),
        falas: Vec::new(),
        iniciar_com_windows: false,
        minimizar_ao_fechar: false,
        erro: None,
    };
    aplicar_config(&mut estado, config);
    estado
}

fn aplicar_config(estado: &mut Estado, config: &Config) {
    estado.ativo = config.ativo;
    estado.volume = config.volume;
    estado.voz.clone_from(&config.voz);
    estado.iniciar_com_windows = config.iniciar_com_windows;
    estado.minimizar_ao_fechar = config.minimizar_ao_fechar;
    estado.categorias = CATEGORIAS
        .iter()
        .map(|(id, nome)| Categoria {
            id: (*id).into(),
            nome: (*nome).into(),
            ligada: config.categoria_ligada(id),
        })
        .collect();
}

struct RelogioReal(Instant);

impl Relogio for RelogioReal {
    fn agora(&self) -> Duration {
        self.0.elapsed()
    }
}

struct Servico {
    config: Config,
    caminho: Result<PathBuf, ErroConfig>,
    estado: Estado,
    anterior: Option<Snapshot>,
    sem_snapshot: u8,
    aguardando_dados: u8,
    tempo_fila: f64,
    motor: Motor,
    selecao: SelecaoLocal,
    lcu_aberto: bool,
    lcu_em_inicio: bool,
    epoca_lcu: u64,
    turno_audio: bool,
    coach: Coach<RelogioReal>,
    textos: Textos,
    campeoes: Vec<Campeao>,
    vozes: Vozes,
    player: Result<Player, ErroVoz>,
    falas: VecDeque<Fala>,
    pendente: Option<Fala>,
    categoria_audio: Option<&'static str>,
    audio_interrompivel: bool,
    corte_pendente: bool,
    testar: bool,
    erro_fonte: Option<String>,
    erro_recursos: Option<String>,
    erro_comando: Option<String>,
    erro_audio: Option<String>,
}

impl Servico {
    fn novo(config: Config, caminho: Result<PathBuf, ErroConfig>) -> Self {
        let mut estado = estado_inicial(&config);
        let vozes = Vozes::abrir(&config.pasta_vozes);
        estado.vozes = vozes.disponiveis();
        let erro_pacote = if estado.vozes.is_empty() {
            Some("Coloque a pasta 'vozes' com os pacotes .pak ao lado do vexar.exe.".into())
        } else {
            vozes
                .erros
                .iter()
                .find(|(id, _)| id == &config.voz || id == "padrao")
                .map(|(id, erro)| {
                    format!(
                        "{}: {erro}",
                        config.pasta_vozes.join(format!("{id}.pak")).display()
                    )
                })
        };
        let textos = Textos::carregar(&config.pasta_dados);
        let campeoes = carregar_campeoes(&config.pasta_dados);
        let metadados = crate::metadados::Metadados::carregar(
            &config.pasta_dados,
            campeoes.as_deref().unwrap_or_default(),
        );
        let erro_recursos = erro_pacote.or_else(|| {
            textos
                .as_ref()
                .err()
                .or(campeoes.as_ref().err())
                .map(|erro| format!("{}: {erro}", config.pasta_dados.display()))
        });
        let erro_recursos = match (erro_recursos, metadados.as_ref().err()) {
            (Some(recursos), Some(metadados)) => Some(format!("{recursos} {metadados}")),
            (None, Some(metadados)) => Some(metadados.to_string()),
            (recursos, None) => recursos,
        };
        let player = Player::novo(config.volume);
        let erro_audio = player.as_ref().err().map(ToString::to_string);
        Self {
            config,
            caminho,
            estado,
            anterior: None,
            sem_snapshot: 0,
            aguardando_dados: 0,
            tempo_fila: 0.0,
            motor: Motor::com_metadados(metadados.unwrap_or_default()),
            selecao: SelecaoLocal::default(),
            lcu_aberto: false,
            lcu_em_inicio: false,
            epoca_lcu: 0,
            turno_audio: false,
            coach: Coach::novo(RelogioReal(Instant::now())),
            textos: textos.unwrap_or_default(),
            campeoes: campeoes.unwrap_or_default(),
            vozes,
            player,
            falas: VecDeque::new(),
            pendente: None,
            categoria_audio: None,
            audio_interrompivel: false,
            corte_pendente: false,
            testar: false,
            erro_fonte: None,
            erro_recursos,
            erro_comando: None,
            erro_audio,
        }
    }

    fn executar(
        mut self,
        mut fonte: Box<dyn Fonte>,
        mut lcu: Option<Monitor>,
        entrada: Receiver<Comando>,
        saida: Sender<Estado>,
    ) {
        let mut proximo_poll = Instant::now();
        let mut publicado = None;
        loop {
            let agora = Instant::now();
            if agora >= proximo_poll {
                self.poll(fonte.as_mut());
                let periodo = if self.estado.conexao == Conexao::EmPartida || self.lcu_em_inicio {
                    Duration::from_millis(400)
                } else {
                    Duration::from_secs(5)
                };
                proximo_poll = agora + periodo;
            }
            if let Some(monitor) = &mut lcu
                && let Some(leitura) = monitor.ciclo(
                    agora,
                    self.estado.conexao != Conexao::EmPartida,
                    self.epoca_lcu,
                )
                && self.processar_lcu(leitura)
            {
                proximo_poll = agora;
            }
            self.audio();
            self.proxima_fala();
            self.estado.erro = self
                .erro_comando
                .clone()
                .or_else(|| self.erro_audio.clone())
                .or_else(|| self.erro_fonte.clone())
                .or_else(|| self.erro_recursos.clone());
            if publicado.as_ref() != Some(&self.estado) {
                if saida.send(self.estado.clone()).is_err() {
                    break;
                }
                publicado = Some(self.estado.clone());
            }
            let espera = proximo_poll
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(40));
            match entrada.recv_timeout(espera) {
                Ok(Comando::Sair) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(comando) => self.comando(comando),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn processar_lcu(&mut self, leitura: LeituraLcu) -> bool {
        if self.estado.conexao == Conexao::EmPartida {
            return false;
        }
        self.lcu_aberto = leitura.aberto;
        let inicio = leitura.aberto
            && leitura
                .fase
                .map_or(self.lcu_em_inicio, crate::lcu::Fase::partida);
        let mudou = inicio && !self.lcu_em_inicio;
        self.lcu_em_inicio = inicio;
        self.estado.conexao = if leitura.aberto {
            Conexao::ClienteAberto
        } else {
            Conexao::Desconectado
        };
        let atualizacao = self.selecao.avaliar(
            leitura,
            self.motor.metadados(),
            &self.campeoes,
            self.tempo_fila,
        );
        if atualizacao.limpar {
            self.coach.limpar_selecao();
        } else if atualizacao.invalidar_turno {
            self.coach.invalidar_turno();
        }
        if self.categoria_audio == Some(selecao::CATEGORIA)
            && (atualizacao.limpar || (atualizacao.invalidar_turno && self.turno_audio))
        {
            self.parar_audio();
        }
        self.coach
            .receber(atualizacao.eventos, self.tempo_fila, &self.config);
        mudou
    }

    fn poll(&mut self, fonte: &mut dyn Fonte) {
        self.processar_snapshot(fonte.snapshot());
    }

    fn processar_snapshot(&mut self, leitura: Result<Option<Snapshot>, ErroRiot>) {
        match leitura {
            Ok(Some(atual)) if atual.tempo().is_some() => {
                if self.estado.conexao != Conexao::EmPartida {
                    self.epoca_lcu = self.epoca_lcu.wrapping_add(1);
                    self.lcu_em_inicio = false;
                    self.selecao = SelecaoLocal::default();
                    self.coach.limpar_selecao();
                    if self.categoria_audio == Some(selecao::CATEGORIA) {
                        self.parar_audio();
                    }
                }
                self.sem_snapshot = 0;
                self.aguardando_dados = 0;
                self.erro_fonte = None;
                let tempo = atual.tempo().unwrap_or_default();
                self.tempo_fila = tempo;
                let reiniciou = self
                    .anterior
                    .as_ref()
                    .and_then(Snapshot::tempo)
                    .is_some_and(|antes| tempo < antes);
                if reiniciou {
                    self.finalizar_partida();
                }
                let eventos = self
                    .motor
                    .avaliar(self.anterior.as_ref(), &atual, &self.config);
                self.coach.receber(eventos, tempo, &self.config);
                self.estado.conexao = Conexao::EmPartida;
                self.estado.tempo_jogo = formatar_tempo(tempo);
                self.estado.campeao = atual
                    .jogador()
                    .map(|j| j.champion_name.clone())
                    .unwrap_or_default();
                self.anterior = Some(atual);
            }
            Ok(None) => {
                self.aguardando_dados = 0;
                self.erro_fonte = None;
                self.sem_partida();
            }
            Ok(Some(_)) => self.aguardar_dados(ErroRiot::Prazo),
            Err(erro) if erro.sem_dados_temporario() => self.aguardar_dados(erro),
            Err(erro) => {
                self.sem_snapshot = 0;
                self.aguardando_dados = 0;
                self.erro_fonte = Some(erro.to_string());
            }
        }
    }

    fn aguardar_dados(&mut self, erro: ErroRiot) {
        self.aguardando_dados = self.aguardando_dados.saturating_add(1);
        self.erro_fonte = (self.aguardando_dados >= 3).then(|| erro.to_string());
        self.sem_partida();
    }

    fn sem_partida(&mut self) {
        self.sem_snapshot = self.sem_snapshot.saturating_add(1);
        if self.anterior.is_some() && self.sem_snapshot < 2 {
            return;
        }
        if self.anterior.take().is_some() {
            self.epoca_lcu = self.epoca_lcu.wrapping_add(1);
            self.finalizar_partida();
            self.motor.reiniciar();
        }
        self.estado.conexao = if self.lcu_aberto {
            Conexao::ClienteAberto
        } else {
            Conexao::Desconectado
        };
        self.estado.tempo_jogo = "00:00".into();
        self.estado.campeao.clear();
    }

    fn finalizar_partida(&mut self) {
        self.coach.fim_partida();
        if self
            .categoria_audio
            .is_some_and(|categoria| categoria != "system")
        {
            self.parar_audio();
        }
    }

    fn comando(&mut self, comando: Comando) {
        let mut novo = self.config.clone();
        match comando {
            Comando::DefinirAtivo(ativo) => novo.ativo = ativo,
            Comando::DefinirVolume(volume) => novo.volume = volume,
            Comando::DefinirVoz(voz) => novo.voz = voz,
            Comando::DefinirCategoria { id, ligada } => {
                novo.categorias.insert(id, ligada);
            }
            Comando::DefinirIniciarComWindows(valor) => novo.iniciar_com_windows = valor,
            Comando::DefinirMinimizarAoFechar(valor) => novo.minimizar_ao_fechar = valor,
            Comando::TestarVoz => {
                self.testar = true;
                return;
            }
            Comando::Sair => return,
        }
        let salvo = self
            .caminho
            .as_ref()
            .map_err(ToString::to_string)
            .and_then(|caminho| {
                novo.salvar(caminho)
                    .map_err(|erro| format!("{}: {erro}", caminho.display()))
            });
        if let Err(erro) = salvo {
            self.erro_comando = Some(erro);
            return;
        }
        self.erro_comando = None;
        if !novo.ativo {
            self.coach.limpar();
        }
        for (id, _) in CATEGORIAS {
            if !novo.categoria_ligada(id) {
                self.coach.desativar(id);
            }
        }
        if self
            .categoria_audio
            .is_some_and(|id| !novo.ativo || !novo.categoria_ligada(id))
        {
            self.parar_audio();
        }
        if self.config.volume != novo.volume
            && let Ok(player) = &self.player
            && let Err(erro) = player.volume(novo.volume)
        {
            self.erro_audio = Some(erro.to_string());
        }
        aplicar_config(&mut self.estado, &novo);
        self.config = novo;
    }

    fn parar_audio(&mut self) {
        self.pendente = None;
        if let Ok(player) = &self.player
            && let Err(erro) = player.parar()
        {
            self.erro_audio = Some(erro.to_string());
            self.coach.terminou();
        }
    }

    fn audio(&mut self) {
        while let Some(retorno) = self
            .player
            .as_ref()
            .ok()
            .and_then(|player| player.retornos().try_recv().ok())
        {
            self.aplicar_retorno(retorno);
        }
    }

    fn aplicar_retorno(&mut self, retorno: RetornoAudio) {
        match retorno {
            RetornoAudio::Iniciou => {
                self.erro_audio = None;
                if let Some(fala) = self.pendente.take() {
                    self.falas.push_front(fala);
                    self.falas.truncate(50);
                    self.estado.falas = self.falas.iter().cloned().collect();
                }
            }
            RetornoAudio::Terminou | RetornoAudio::Interrompeu => {
                self.pendente = None;
                self.categoria_audio = None;
                self.audio_interrompivel = false;
                self.corte_pendente = false;
                if matches!(retorno, RetornoAudio::Interrompeu) {
                    self.coach.interrompeu();
                } else {
                    self.coach.terminou();
                }
            }
            RetornoAudio::Erro(erro) => {
                self.erro_audio = Some(erro.to_string());
                self.pendente = None;
                self.categoria_audio = None;
                self.audio_interrompivel = false;
                self.corte_pendente = false;
                self.coach.terminou();
            }
        }
    }

    fn proxima_fala(&mut self) {
        let Ok(player) = &self.player else {
            return;
        };
        let tempo = self.tempo_fila;
        if self.audio_interrompivel
            && !self.corte_pendente
            && self.coach.tem_urgente(&self.config, tempo)
        {
            match player.interromper() {
                Ok(()) => self.corte_pendente = true,
                Err(erro) => {
                    self.audio_interrompivel = false;
                    self.erro_audio = Some(erro.to_string());
                }
            }
            return;
        }
        let teste = self.coach.disponivel(&self.config)
            && !self.coach.tem_urgente(&self.config, tempo)
            && std::mem::take(&mut self.testar);
        let evento = if teste {
            Some(evento_teste(tempo))
        } else {
            self.coach.proximo(&self.config, tempo)
        };
        let Some(evento) = evento else {
            return;
        };
        self.tocar_evento(evento, teste);
    }

    fn tocar_evento(&mut self, evento: Evento, teste: bool) {
        let Some(selecao) = &evento.selecao else {
            return;
        };
        let Some(clipe) = self
            .vozes
            .resolver(&self.config.voz, selecao, &self.campeoes)
        else {
            if evento.categoria != selecao::CATEGORIA {
                self.erro_audio = Some(ErroVoz::Ausente(format!("{selecao:?}")).to_string());
            }
            return;
        };
        let clipes = match self.vozes.sequencia(clipe, &evento.detalhe, &self.campeoes) {
            Ok(clipes) => clipes,
            Err(erro) => {
                if evento.categoria != selecao::CATEGORIA || !matches!(erro, ErroVoz::Ausente(_)) {
                    self.erro_audio = Some(erro.to_string());
                }
                return;
            }
        };
        let texto = self
            .textos
            .texto_sequencia(&clipes, &evento.detalhe, &self.estado.campeao);
        let resultado = clipes
            .iter()
            .map(|clipe| self.vozes.ler(clipe))
            .collect::<Result<Vec<_>, _>>();
        if let Ok(player) = &self.player {
            match resultado.and_then(|audios| player.tocar(audios)) {
                Ok(()) => {
                    if teste {
                        self.coach.iniciou_manual();
                    } else {
                        self.coach.iniciou(&evento);
                    }
                    self.categoria_audio = (!teste).then_some(evento.categoria);
                    self.turno_audio = selecao::fala_de_turno(&evento);
                    self.audio_interrompivel = !teste && crate::coach::interrompivel(&evento);
                    self.pendente = registrar_fala(&evento, texto, teste);
                }
                Err(erro) => self.erro_audio = Some(erro.to_string()),
            }
        }
    }
}

pub fn formatar_tempo(tempo: f64) -> String {
    let segundos = tempo as u64;
    format!("{:02}:{:02}", segundos / 60, segundos % 60)
}

fn evento_teste(tempo: f64) -> Evento {
    Evento {
        categoria: "system",
        selecao: Some(Selecao::Grupo("system.opening.2".into())),
        tempo,
        ate: tempo + 10.0,
        detalhe: Detalhe::Nenhum,
    }
}

fn registrar_fala(evento: &Evento, texto: String, teste: bool) -> Option<Fala> {
    (!teste).then(|| Fala {
        hora: formatar_tempo(if evento.categoria == selecao::CATEGORIA {
            0.0
        } else {
            evento.tempo
        }),
        categoria: evento.categoria.into(),
        texto,
    })
}

#[cfg(test)]
mod testes {
    use super::*;
    use reqwest::StatusCode;
    use serde_json::{Value, json};
    use std::{fs::File, io::Write, path::Path};
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn config(pasta: &Path) -> Config {
        Config {
            pasta_vozes: pasta.join("vozes"),
            pasta_dados: pasta.join("dados"),
            lockfile_lcu: pasta.join("lockfile"),
            ..Config::default()
        }
    }

    fn snapshot(tempo: u32, eventos: &[Value]) -> Snapshot {
        serde_json::from_value(json!({
            "gameData": { "gameTime": tempo, "gameMode": "CLASSIC", "mapNumber": 11 },
            "activePlayer": { "summonerName": "Lume" },
            "allPlayers": [{ "summonerName": "Lume", "team": "ORDER" }],
            "events": { "Events": eventos },
        }))
        .unwrap()
    }

    fn chave(evento: Evento) -> String {
        if let Some(Selecao::Grupo(chave)) = evento.selecao {
            chave
        } else {
            panic!("Seleção inesperada")
        }
    }

    #[test]
    fn falta_curta_preserva_partida_e_falta_confirmada_limpa_ids_preservando_vitoria() {
        let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let config = config(pasta.path());
        let mut servico = Servico::novo(config.clone(), Ok(pasta.path().join("config.toml")));
        let baron = json!({"EventName":"BaronKill","EventID":1,"EventTime":96,"KillerName":"Lume"});
        let atual = snapshot(100, std::slice::from_ref(&baron));
        servico.processar_snapshot(Ok(Some(atual)));
        servico.processar_snapshot(Ok(None));
        assert_eq!(servico.estado.conexao, Conexao::EmPartida);
        assert_eq!(
            servico.anterior.as_ref().and_then(Snapshot::tempo),
            Some(100.0)
        );
        servico.processar_snapshot(Ok(Some(snapshot(101, std::slice::from_ref(&baron)))));
        assert!(servico.coach.proximo(&config, 101.0).is_none());

        let fim = json!({"EventName":"GameEnd","EventID":2,"EventTime":104,"Result":"Win"});
        servico.processar_snapshot(Ok(Some(snapshot(104, &[baron, fim]))));
        servico.processar_snapshot(Ok(None));
        servico.processar_snapshot(Ok(None));
        assert!(servico.anterior.is_none());
        assert_eq!(servico.estado.conexao, Conexao::Desconectado);

        servico.processar_snapshot(Ok(Some(snapshot(200, &[]))));
        assert_eq!(
            chave(servico.coach.proximo(&config, 200.0).unwrap()),
            "system.win"
        );
        assert!(servico.coach.proximo(&config, 200.0).is_none());
        let dragao = json!({"EventName":"DragonKill","EventID":1,"EventTime":204,
            "KillerName":"Lume","DragonType":"Fire"});
        servico.processar_snapshot(Ok(Some(snapshot(204, &[dragao]))));
        assert_eq!(
            chave(servico.coach.proximo(&config, 204.0).unwrap()),
            "objectives.dragon_ally_infernal"
        );
    }

    #[test]
    fn carregamento_so_vira_erro_depois_de_tres_polls() {
        let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let config = config(pasta.path());
        let mut servico = Servico::novo(config, Ok(pasta.path().join("config.toml")));
        servico.processar_snapshot(Err(ErroRiot::Status(StatusCode::NOT_FOUND)));
        assert!(servico.erro_fonte.is_none());
        servico.processar_snapshot(Err(ErroRiot::Prazo));
        assert!(servico.erro_fonte.is_none());
        servico.processar_snapshot(Err(ErroRiot::Status(StatusCode::NOT_FOUND)));
        assert!(
            servico
                .erro_fonte
                .as_deref()
                .unwrap()
                .contains("partida carregou")
        );
        servico.processar_snapshot(Ok(Some(snapshot(3, &[]))));
        assert!(servico.erro_fonte.is_none());
        servico.processar_snapshot(Err(ErroRiot::Prazo));
        assert!(servico.erro_fonte.is_none());
    }

    #[test]
    fn teste_manual_com_coach_e_system_desligados_nao_entra_no_historico() {
        let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let mut config = config(pasta.path());
        config.ativo = false;
        config.categorias.insert("system".into(), false);
        std::fs::create_dir_all(&config.pasta_vozes).unwrap();
        let mut zip = ZipWriter::new(File::create(config.pasta_vozes.join("padrao.pak")).unwrap());
        zip.start_file("manifest.json", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(br#"{"format":1,"lines":{"system.opening.2":{"files":["teste.mp3"]}}}"#)
            .unwrap();
        zip.start_file("teste.mp3", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"Fixture sem audio").unwrap();
        zip.finish().unwrap();
        let mut servico = Servico::novo(config, Ok(pasta.path().join("config.toml")));
        servico.comando(Comando::TestarVoz);
        servico.proxima_fala();
        // O comando chegou ao player, mesmo sem dispositivo: o decodificador rejeita a fixture.
        let retorno = servico
            .player
            .as_ref()
            .unwrap()
            .retornos()
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert!(matches!(retorno, RetornoAudio::Erro(ErroVoz::Decoder(_))));
        // Simula o início de um clipe válido, sem depender do dispositivo da máquina.
        servico.aplicar_retorno(RetornoAudio::Iniciou);
        assert!(servico.estado.falas.is_empty());
        assert!(servico.pendente.is_none());
    }

    #[test]
    fn inicia_sem_vozes_e_publica_a_instrucao_na_faixa_de_erro() {
        struct SemPartida;
        impl Fonte for SemPartida {
            fn snapshot(&mut self) -> Result<Option<Snapshot>, ErroRiot> {
                Ok(None)
            }
        }

        let pasta = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let servico = iniciar_com_fonte(
            config(pasta.path()),
            pasta.path().join("config.toml"),
            SemPartida,
        );
        let estado = servico
            .estados()
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert_eq!(estado.conexao, Conexao::Desconectado);
        assert!(estado.vozes.is_empty());
        assert!(
            estado
                .erro
                .unwrap()
                .contains("Coloque a pasta 'vozes' com os pacotes .pak ao lado do vexar.exe.")
        );
        servico.encerrar().unwrap();
    }
}
