use std::{
    ffi::OsStr,
    io,
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use vexar_ui::Alca;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{
            CreateEventW, CreateMutexW, GetCurrentThreadId, ReleaseMutex, SetEvent,
            WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, CreateWindowExW, DestroyWindow, EnumThreadWindows, FindWindowExW,
        FlashWindow, GetWindowTextW, GetWindowThreadProcessId, HWND_MESSAGE, IsIconic,
        MB_ICONERROR, MB_OK, MessageBoxW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    },
};

pub struct Instancia {
    janela_sinal: HWND,
    sinal: Handle,
    _posse: Posse,
}

impl Instancia {
    /// None significa que a execução existente já recebeu um pedido para abrir.
    pub fn abrir() -> io::Result<Option<Self>> {
        Self::abrir_nome("Vexar.23a32ba1")
    }

    fn abrir_nome(nome: &str) -> io::Result<Option<Self>> {
        let mutex_nome = largo(&format!("Local\\{nome}.mutex"));
        let sinal_nome = largo(&format!("Local\\{nome}.abrir"));
        let titulo = largo(nome);
        let classe = largo("STATIC");
        // SAFETY: nomes UTF-16 terminados em NUL, ponteiro de segurança nulo solicita o padrão.
        let mutex = Handle::novo(unsafe { CreateMutexW(null(), 0, mutex_nome.as_ptr()) })?;
        // SAFETY: mesmas condições de CreateMutexW. O evento usa reset automático.
        let sinal = Handle::novo(unsafe { CreateEventW(null(), 0, 0, sinal_nome.as_ptr()) })?;
        let limite = Instant::now() + Duration::from_secs(2);
        loop {
            // SAFETY: o handle continua válido em toda a espera não bloqueante.
            match unsafe { WaitForSingleObject(mutex.0, 0) } {
                WAIT_OBJECT_0 | WAIT_ABANDONED => {
                    let posse = Posse(mutex);
                    // SAFETY: STATIC é fornecida pelo sistema, os nomes permanecem válidos na
                    // chamada e HWND_MESSAGE cria uma janela invisível só para endereçamento.
                    let janela_sinal = unsafe {
                        CreateWindowExW(
                            0,
                            classe.as_ptr(),
                            titulo.as_ptr(),
                            0,
                            0,
                            0,
                            0,
                            0,
                            HWND_MESSAGE,
                            null_mut(),
                            GetModuleHandleW(null()),
                            null(),
                        )
                    };
                    if janela_sinal.is_null() {
                        return Err(io::Error::last_os_error());
                    }
                    return Ok(Some(Self {
                        janela_sinal,
                        sinal,
                        _posse: posse,
                    }));
                }
                WAIT_TIMEOUT => {}
                _ => return Err(io::Error::last_os_error()),
            }
            // SAFETY: os nomes são UTF-16 terminados em NUL. Na janela existente,
            // a chamada escreve um PID no u32 válido; o Windows controla a permissão de foco.
            let encontrou = unsafe {
                let janela =
                    FindWindowExW(HWND_MESSAGE, null_mut(), classe.as_ptr(), titulo.as_ptr());
                if janela.is_null() {
                    false
                } else {
                    let mut pid = 0;
                    GetWindowThreadProcessId(janela, &mut pid);
                    if pid != 0 {
                        AllowSetForegroundWindow(pid);
                    }
                    true
                }
            };
            if encontrou || Instant::now() >= limite {
                // SAFETY: sinal é um handle válido para evento até o fim da chamada.
                if unsafe { SetEvent(sinal.0) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn pediu_abertura(&self) -> bool {
        // SAFETY: o evento pertence a self e permanece válido durante a consulta.
        unsafe { WaitForSingleObject(self.sinal.0, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for Instancia {
    fn drop(&mut self) {
        // SAFETY: a janela auxiliar é destruída na mesma thread que a criou.
        unsafe {
            DestroyWindow(self.janela_sinal);
        }
    }
}

struct Handle(HANDLE);

impl Handle {
    fn novo(valor: HANDLE) -> io::Result<Self> {
        if valor.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(valor))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: o handle é válido e tem um único dono.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct Posse(Handle);

impl Drop for Posse {
    fn drop(&mut self) {
        // SAFETY: o mutex foi adquirido nesta thread e continua válido.
        unsafe {
            ReleaseMutex(self.0.0);
        }
    }
}

pub fn trazer_janela(alca: &Alca) {
    alca.mostrar();
    // Enfileirado após mostrar para também funcionar quando a janela inicia na bandeja.
    let _ = slint::invoke_from_event_loop(|| {
        // SAFETY: callback com ABI Win32, sem contexto emprestado, executado na thread do loop.
        unsafe {
            EnumThreadWindows(GetCurrentThreadId(), Some(focar_vexar), 0);
        }
    });
}

unsafe extern "system" fn focar_vexar(janela: HWND, _: LPARAM) -> i32 {
    let mut titulo = [0_u16; 16];
    // SAFETY: HWND é fornecido por EnumThreadWindows, buffer gravável de 16 u16.
    let tamanho = unsafe { GetWindowTextW(janela, titulo.as_mut_ptr(), 16) };
    const VEXAR: [u16; 5] = [
        b'V' as u16,
        b'E' as u16,
        b'X' as u16,
        b'A' as u16,
        b'R' as u16,
    ];
    if tamanho != 5 || titulo.get(..5) != Some(&VEXAR) {
        return 1;
    }
    // SAFETY: o HWND é da janela VEXAR enumerada na thread atual.
    unsafe {
        if IsIconic(janela) != 0 {
            ShowWindow(janela, SW_RESTORE);
        }
        if SetForegroundWindow(janela) == 0 {
            FlashWindow(janela, 1);
        }
    }
    0
}

pub fn mostrar_erro(erro: &str) {
    let mensagem = largo(erro);
    let titulo = largo("VEXAR");
    // SAFETY: ambos os buffers UTF-16 têm NUL final e vivem até a caixa fechar.
    unsafe {
        MessageBoxW(
            null_mut(),
            mensagem.as_ptr(),
            titulo.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn largo(texto: &str) -> Vec<u16> {
    OsStr::new(texto)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn segunda_execucao_sinaliza_primeira_e_libera_apos_saida() {
        let nome = format!("Vexar.Teste.{}", std::process::id());
        let principal = Instancia::abrir_nome(&nome).unwrap().unwrap();
        assert!(!principal.pediu_abertura());
        let segundo_nome = nome.clone();
        let chamou = thread::spawn(move || Instancia::abrir_nome(&segundo_nome).unwrap().is_none());
        assert!(chamou.join().unwrap());
        assert!(principal.pediu_abertura());
        assert!(!principal.pediu_abertura());
        drop(principal);
        assert!(Instancia::abrir_nome(&nome).unwrap().is_some());
    }
}
