use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALOR: &str = "Vexar";

pub trait Autostart {
    fn consultar(&self) -> io::Result<bool>;
    fn definir(&self, ligar: bool) -> io::Result<()>;
}

pub struct RegistroWindows(pub PathBuf);

impl Autostart for RegistroWindows {
    fn consultar(&self) -> io::Result<bool> {
        let usuario = RegKey::predef(HKEY_CURRENT_USER);
        presente(
            usuario
                .open_subkey_with_flags(RUN, KEY_QUERY_VALUE)
                .and_then(|chave| chave.get_raw_value(VALOR)),
        )
    }

    fn definir(&self, ligar: bool) -> io::Result<()> {
        let usuario = RegKey::predef(HKEY_CURRENT_USER);
        if ligar {
            let (chave, _) = usuario.create_subkey_with_flags(RUN, KEY_SET_VALUE)?;
            chave.set_value(VALOR, &comando_exec(&self.0))
        } else {
            match usuario
                .open_subkey_with_flags(RUN, KEY_SET_VALUE)
                .and_then(|chave| chave.delete_value(VALOR))
            {
                Err(erro) if erro.kind() == io::ErrorKind::NotFound => Ok(()),
                resultado => resultado,
            }
        }
    }
}

fn presente<T>(resultado: io::Result<T>) -> io::Result<bool> {
    match resultado {
        Ok(_) => Ok(true),
        Err(erro) if erro.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(erro) => Err(erro),
    }
}

fn comando_exec(exe: &Path) -> OsString {
    let mut comando = OsString::from("\"");
    comando.push(exe);
    comando.push("\" --minimizado");
    comando
}

pub struct Inicio<A> {
    registro: A,
    ligado: Option<bool>,
}

impl<A: Autostart> Inicio<A> {
    pub fn novo(registro: A) -> (Self, Option<&'static str>) {
        let ligado = registro.consultar().ok();
        let erro = ligado.is_none().then_some(
            "Falha ao consultar a inicialização automática. Confira as permissões da sua conta do Windows.",
        );
        (Self { registro, ligado }, erro)
    }

    pub fn ligado(&self) -> bool {
        self.ligado.unwrap_or(false)
    }

    pub fn definir(&mut self, novo: bool) -> io::Result<()> {
        if self.ligado != Some(novo) {
            self.registro.definir(novo)?;
            self.ligado = Some(novo);
        }
        Ok(())
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct RegistroFalso {
        atual: Cell<bool>,
        falha: Cell<bool>,
        operacoes: RefCell<Vec<bool>>,
    }

    impl Autostart for RegistroFalso {
        fn consultar(&self) -> io::Result<bool> {
            Ok(self.atual.get())
        }

        fn definir(&self, novo: bool) -> io::Result<()> {
            self.operacoes.borrow_mut().push(novo);
            if self.falha.get() {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            self.atual.set(novo);
            Ok(())
        }
    }

    #[test]
    fn inicializar_so_le_e_operacao_com_falha_reverte_interruptor() {
        let (mut inicio, erro) = Inicio::novo(RegistroFalso::default());
        assert!(erro.is_none());
        assert!(!inicio.ligado());
        assert!(inicio.registro.operacoes.borrow().is_empty());
        inicio.definir(true).unwrap();
        inicio.definir(true).unwrap();
        assert!(inicio.ligado());
        inicio.registro.falha.set(true);
        assert!(inicio.definir(false).is_err());
        assert!(inicio.ligado());
        inicio.registro.falha.set(false);
        inicio.definir(false).unwrap();
        assert!(!inicio.ligado());
        assert_eq!(*inicio.registro.operacoes.borrow(), [true, false, false]);
    }

    #[test]
    fn comando_usa_aspas_e_inicia_minimizado() {
        let caminho = Path::new(r"C:\Program Files\VEXAR\vexar.exe");
        assert_eq!(
            comando_exec(caminho),
            r#""C:\Program Files\VEXAR\vexar.exe" --minimizado"#
        );
    }
}
