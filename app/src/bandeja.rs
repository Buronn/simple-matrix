//! Ícono junto al reloj (bandeja del sistema), para dejar Simple Matrix abierta sin la ventana,
//! y las opciones "Abrir al iniciar Windows" y "Al cerrar, seguir junto al reloj".
//!
//! El ícono vive en un hilo propio con una ventana invisible que recibe sus clics. La ventana de
//! egui se oculta y se muestra con ShowWindow: así funciona aunque egui no esté dibujando.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

const TITULO: &str = "Simple Matrix";
const WM_ICONO: u32 = WM_APP + 1;
const ID_ABRIR: usize = 1;
const ID_SALIR: usize = 2;

/// Ventana invisible dueña del ícono (0 si todavía no existe).
static BANDEJA: AtomicIsize = AtomicIsize::new(0);
/// true cuando hay que cerrar de verdad (Salir, o para instalar una versión nueva).
static SALIENDO: AtomicBool = AtomicBool::new(false);

pub fn saliendo() -> bool {
    SALIENDO.load(Ordering::Relaxed)
}

/// La próxima vez que se cierre la ventana, cerrar Simple Matrix en vez de ocultarla.
pub fn salir_de_verdad() {
    SALIENDO.store(true, Ordering::Relaxed);
}

/// Pone el ícono junto al reloj.
pub fn iniciar() {
    std::thread::spawn(|| unsafe { hilo() });
}

/// Quita el ícono (al cerrar).
pub fn quitar() {
    let h = BANDEJA.swap(0, Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &datos(HWND(h as _)));
        }
    }
}

/// Muestra un globo junto al ícono.
pub fn globo(titulo: &str, texto: &str) {
    let h = BANDEJA.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    let mut d = datos(HWND(h as _));
    d.uFlags = NIF_INFO;
    copiar(&mut d.szInfoTitle, titulo);
    copiar(&mut d.szInfo, texto);
    d.dwInfoFlags = NIIF_INFO;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}

/// La ventana de Simple Matrix de este proceso (la de egui).
pub fn ventana_principal() -> Option<HWND> {
    static PRINCIPAL: AtomicIsize = AtomicIsize::new(0);
    let h = PRINCIPAL.load(Ordering::Relaxed);
    if h != 0 && unsafe { IsWindow(HWND(h as _)).as_bool() } {
        return Some(HWND(h as _));
    }
    let h = buscar_principal()?;
    PRINCIPAL.store(h.0 as isize, Ordering::Relaxed);
    Some(h)
}

/// ¿La ventana ya se ve? (eframe la crea oculta y la muestra después del primer cuadro).
pub fn ventana_visible() -> bool {
    ventana_principal().map_or(true, |h| unsafe { IsWindowVisible(h).as_bool() })
}

fn buscar_principal() -> Option<HWND> {
    unsafe extern "system" fn cada(h: HWND, l: LPARAM) -> BOOL {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == GetCurrentProcessId() && h.0 as isize != BANDEJA.load(Ordering::Relaxed) {
            let mut buf = [0u16; 64];
            let n = GetWindowTextW(h, &mut buf) as usize;
            if String::from_utf16_lossy(&buf[..n]) == TITULO {
                *(l.0 as *mut isize) = h.0 as isize;
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut h: isize = 0;
    unsafe {
        let _ = EnumWindows(Some(cada), LPARAM(&mut h as *mut isize as isize));
    }
    (h != 0).then(|| HWND(h as _))
}

/// true mientras la ventana está en segundo plano (minimizada y sin botón en la barra de tareas).
static EN_SEGUNDO_PLANO: AtomicBool = AtomicBool::new(false);

pub fn en_segundo_plano() -> bool {
    EN_SEGUNDO_PLANO.load(Ordering::Relaxed)
}

/// Quita (o vuelve a poner) el botón de la ventana en la barra de tareas.
unsafe fn boton_barra(h: HWND, poner: bool) {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    if let Ok(t) = CoCreateInstance::<_, ITaskbarList>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
        if t.HrInit().is_ok() {
            let _ = if poner { t.AddTab(h) } else { t.DeleteTab(h) };
        }
    }
}

/// Deja Simple Matrix en segundo plano. La ventana se minimiza y se quita de la barra de tareas
/// y de Alt+Tab, en vez de ocultarse: con la ventana oculta, eframe espera un cuadro que Windows
/// nunca dibuja y gasta un núcleo de la CPU sin parar.
pub fn ocultar_ventana() {
    let Some(h) = ventana_principal() else { return };
    EN_SEGUNDO_PLANO.store(true, Ordering::Relaxed);
    unsafe {
        let _ = ShowWindow(h, SW_MINIMIZE);
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_TOOLWINDOW.0 as isize);
        boton_barra(h, false);
    }
}

pub fn mostrar_ventana() {
    let Some(h) = ventana_principal() else { return };
    unsafe {
        if EN_SEGUNDO_PLANO.swap(false, Ordering::Relaxed) {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_TOOLWINDOW.0 as isize));
            boton_barra(h, true);
        }
        let _ = ShowWindow(h, if IsIconic(h).as_bool() { SW_RESTORE } else { SW_SHOW });
        let _ = SetForegroundWindow(h);
    }
}

fn datos(h: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, ..Default::default() }
}

fn copiar(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(n).chain([0])) {
        *d = c;
    }
}

unsafe fn agregar_icono(h: HWND) {
    let inst = GetModuleHandleW(None).unwrap_or_default();
    // El ícono 1 es el que build.rs metió dentro del .exe.
    let icono = LoadImageW(
        inst,
        PCWSTR(1 as _),
        IMAGE_ICON,
        GetSystemMetrics(SM_CXSMICON),
        GetSystemMetrics(SM_CYSMICON),
        LR_DEFAULTCOLOR,
    )
    .map(|i| HICON(i.0))
    .unwrap_or_default();
    let mut d = datos(h);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    d.uCallbackMessage = WM_ICONO;
    d.hIcon = icono;
    copiar(&mut d.szTip, TITULO);
    let _ = Shell_NotifyIconW(NIM_ADD, &d);
}

unsafe fn hilo() {
    let inst = GetModuleHandleW(None).unwrap_or_default();
    let clase = w!("SimpleMatrixBandeja");
    let wc = WNDCLASSW { lpfnWndProc: Some(proc_ventana), hInstance: inst.into(), lpszClassName: clase, ..Default::default() };
    RegisterClassW(&wc);
    let Ok(h) = CreateWindowExW(Default::default(), clase, clase, WINDOW_STYLE(0), 0, 0, 0, 0, None, None, inst, None) else {
        return;
    };
    BANDEJA.store(h.0 as isize, Ordering::Relaxed);
    agregar_icono(h);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

fn taskbar_created() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

/// Cierra Simple Matrix: egui cierra la ventana y guarda (también en segundo plano: ahí
/// `update` no cancela el cierre).
fn salir() {
    salir_de_verdad();
    match ventana_principal() {
        Some(v) => unsafe {
            let _ = PostMessageW(v, WM_CLOSE, WPARAM(0), LPARAM(0));
            // Por si egui no alcanza a cerrar.
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(3));
                quitar();
                std::process::exit(0);
            });
        },
        _ => {
            quitar();
            std::process::exit(0);
        }
    }
}

unsafe fn menu(h: HWND) {
    let Ok(m) = CreatePopupMenu() else { return };
    let abrir = windows::core::HSTRING::from(common::tr!("Open Simple Matrix", "Abrir Simple Matrix"));
    let salir_txt = windows::core::HSTRING::from(common::tr!("Quit", "Salir"));
    let _ = AppendMenuW(m, MF_STRING, ID_ABRIR, &abrir);
    let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(m, MF_STRING, ID_SALIR, &salir_txt);
    let _ = SetMenuDefaultItem(m, ID_ABRIR as u32, 0);
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    // Sin esto el menú no se cierra al hacer clic afuera.
    let _ = SetForegroundWindow(h);
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, 0, h, None).0 as usize;
    let _ = PostMessageW(h, WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(m);
    match id {
        ID_ABRIR => mostrar_ventana(),
        ID_SALIR => salir(),
        _ => {}
    }
}

unsafe extern "system" fn proc_ventana(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ICONO => {
            match lp.0 as u32 {
                // Clic en el ícono, o en un globo (por ejemplo, el de versión nueva).
                m if m == WM_LBUTTONUP || m == NIN_BALLOONUSERCLICK => mostrar_ventana(),
                WM_RBUTTONUP | WM_CONTEXTMENU => menu(h),
                _ => {}
            }
            LRESULT(0)
        }
        // Windows se apaga, o el instalador pide cerrar la app (Restart Manager).
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wp.0 != 0 {
                quitar();
                std::process::exit(0);
            }
            LRESULT(0)
        }
        // El Explorador se reinició: volver a poner el ícono.
        m if m == taskbar_created() && m != 0 => {
            agregar_icono(h);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

// ---- Opciones (en el registro del usuario, no en config.toml: son de este PC)

const CLAVE: &str = r"Software\Simple Matrix";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALOR_RUN: &str = "Simple Matrix";
/// Argumento con el que Windows abre Simple Matrix al iniciar: sin ventana, solo el ícono.
pub const ARG_BANDEJA: &str = "--bandeja";

fn leer_dword(nombre: &str) -> Option<u32> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(CLAVE, KEY_READ).ok()?.get_value(nombre).ok()
}

fn escribir_dword(nombre: &str, v: u32) {
    if let Ok((k, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(CLAVE) {
        let _ = k.set_value(nombre, &v);
    }
}

/// Al cerrar la ventana, ¿seguir junto al reloj? (sí, si nunca se eligió).
pub fn seguir_al_cerrar() -> bool {
    leer_dword("SeguirAlCerrar").unwrap_or(1) != 0
}

pub fn set_seguir_al_cerrar(si: bool) {
    escribir_dword("SeguirAlCerrar", si as u32);
}

/// ¿Ya se mostró el globo que explica dónde quedó Simple Matrix?
pub fn globo_visto() -> bool {
    leer_dword("GloboVisto").unwrap_or(0) != 0
}

pub fn marcar_globo_visto() {
    escribir_dword("GloboVisto", 1);
}

fn comando_inicio() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" {ARG_BANDEJA}", exe.display()))
}

pub fn con_windows() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN, KEY_READ)
        .and_then(|k| k.get_value::<String, _>(VALOR_RUN))
        .is_ok()
}

pub fn set_con_windows(si: bool) -> Result<(), String> {
    let k = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN, KEY_READ | KEY_WRITE)
        .map_err(error_inicio)?;
    let r = if si {
        k.set_value(VALOR_RUN, &comando_inicio().unwrap_or_default())
    } else {
        match k.delete_value(VALOR_RUN) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    };
    r.map_err(error_inicio)
}

fn error_inicio(e: std::io::Error) -> String {
    common::tr!(fmt "Couldn't change Windows startup: {e}", "No pude cambiar el inicio de Windows: {e}")
}

/// Si Simple Matrix se abre con Windows, apuntar a este .exe (por si se instaló en otra carpeta).
pub fn refrescar_con_windows() {
    if con_windows() {
        let _ = set_con_windows(true);
    }
}

/// Desde otra copia de Simple Matrix (el usuario la abrió de nuevo): pedirle a la que ya está
/// abierta que muestre su ventana. Devuelve false si no la encontró.
pub fn pedir_mostrar() -> bool {
    unsafe {
        let Ok(h) = FindWindowW(w!("SimpleMatrixBandeja"), None) else { return false };
        // Esta copia tiene permiso para pasar una ventana al frente; se lo cede a la otra.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        PostMessageW(h, WM_ICONO, WPARAM(0), LPARAM(WM_LBUTTONUP as isize)).is_ok()
    }
}
