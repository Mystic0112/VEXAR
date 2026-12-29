use std::io::Cursor;
use thiserror::Error;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

const ICONE: &[u8] = include_bytes!("../../ui/assets/icone.png");

#[derive(Error, Debug)]
pub enum ErroBandeja {
    #[error("Falha ao criar o ícone da bandeja.")]
    Png(#[from] png::DecodingError),
    #[error("Formato inválido do ícone da bandeja.")]
    Formato,
    #[error("Falha ao preparar o ícone da bandeja.")]
    Icone(#[from] tray_icon::BadIcon),
    #[error("Falha ao registrar o ícone da bandeja.")]
    Bandeja(#[from] tray_icon::Error),
    #[error("Falha ao criar o menu da bandeja.")]
    Menu(#[from] tray_icon::menu::Error),
}

pub enum Acao {
    Abrir,
    AlternarCoach,
    Sair,
}

pub struct Bandeja {
    icone: TrayIcon,
    abrir: MenuItem,
    coach: MenuItem,
    sair: MenuItem,
    ativo: bool,
}

impl Bandeja {
    pub fn nova(ativo: bool) -> Result<Self, ErroBandeja> {
        let menu = Menu::new();
        let abrir = MenuItem::new("Abrir", true, None);
        let coach = MenuItem::new(rotulo(ativo), true, None);
        let sair = MenuItem::new("Sair", true, None);
        menu.append_items(&[&abrir, &coach, &sair])?;
        let icone = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("VEXAR")
            .with_menu_on_left_click(false)
            .with_icon(icone()?)
            .build()?;
        // A criação pode aguardar o Explorer quando o Shell ainda não registrou o ícone.
        icone.set_tooltip(Some("VEXAR"))?;
        Ok(Self {
            icone,
            abrir,
            coach,
            sair,
            ativo,
        })
    }

    pub fn refletir(&mut self, ativo: bool) {
        if self.ativo != ativo {
            self.coach.set_text(rotulo(ativo));
            self.ativo = ativo;
        }
    }

    pub fn acoes(&self) -> impl Iterator<Item = Acao> + '_ {
        let menu = MenuEvent::receiver().try_iter().filter_map(|evento| {
            if evento.id == self.abrir.id() {
                Some(Acao::Abrir)
            } else if evento.id == self.coach.id() {
                Some(Acao::AlternarCoach)
            } else if evento.id == self.sair.id() {
                Some(Acao::Sair)
            } else {
                None
            }
        });
        let cliques = TrayIconEvent::receiver()
            .try_iter()
            .filter_map(|evento| match evento {
                TrayIconEvent::Click {
                    id,
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } if id == self.icone.id() => Some(Acao::Abrir),
                _ => None,
            });
        menu.chain(cliques)
    }
}

fn rotulo(ativo: bool) -> &'static str {
    if ativo {
        "Desativar coach"
    } else {
        "Ativar coach"
    }
}

fn icone() -> Result<Icon, ErroBandeja> {
    let mut decoder = png::Decoder::new(Cursor::new(ICONE)).read_info()?;
    let mut bytes = vec![0; decoder.output_buffer_size().ok_or(ErroBandeja::Formato)?];
    let quadro = decoder.next_frame(&mut bytes)?;
    if quadro.color_type != png::ColorType::Rgba || quadro.bit_depth != png::BitDepth::Eight {
        return Err(ErroBandeja::Formato);
    }
    bytes.truncate(quadro.buffer_size());
    Ok(Icon::from_rgba(bytes, quadro.width, quadro.height)?)
}

#[cfg(test)]
mod testes {
    #[test]
    fn icone_embutido_pode_ser_decodificado() {
        assert!(super::icone().is_ok());
    }
}
