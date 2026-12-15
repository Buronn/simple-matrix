# Simple Matrix

[English](README.md) · **Español**

Driver ASIO + aplicación para juntar una interfaz de audio con dispositivos de Windows
(micrófonos USB, sonido de la PC, aplicaciones, cables virtuales) en cualquier DAW.

## Descargar

**[SimpleMatrix-Setup.exe (última versión)](https://github.com/Buronn/simple-matrix/releases/latest/download/SimpleMatrix-Setup.exe)**
· [todas las versiones](https://github.com/Buronn/simple-matrix/releases)

Instrucciones para usuarios: [`LEEME.txt`](LEEME.txt) (español) y [`README.txt`](README.txt) (inglés), se instalan junto al programa. Windows puede mostrar
un aviso de SmartScreen porque el instalador no tiene firma digital: "Más información" >
"Ejecutar de todas formas".

## Estructura

| Carpeta | Qué es |
|---|---|
| `common/` | Configuración, memoria compartida app↔driver, ASIO, dispositivos y aplicaciones de Windows |
| `driver/` | `simple_matrix.dll`: driver ASIO (objeto COM) que carga el DAW |
| `app/` | `SimpleMatrix.exe`: ventana de configuración (egui) |
| `installer/` | Script de Inno Setup |
| `build.ps1` | Compila todo y arma el instalador con la versión de `Cargo.toml` |
| `.github/workflows/` | Pipeline: build en cada push, release al subir un tag `vX.Y.Z` |

## Compilar

Necesitas Rust (toolchain MSVC) e [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
.\build.ps1             # cargo build --release + instalador
cargo test --release    # deriva de reloj y compatibilidad (config.toml, memoria compartida)
```

Resultado: `dist\SimpleMatrix-Setup.exe`. El runtime de C va enlazado estático
(`.cargo/config.toml`), así que no hace falta instalar Visual C++ Redistributable.

## Versiones

La versión está en un solo lugar: `[workspace.package] version` de `Cargo.toml`. De ahí la toman
la ventana (arriba, junto al título), el instalador y la lista de programas de Windows.

Para sacar una versión nueva:

```bash
# 1. Cambia la versión en Cargo.toml (por ejemplo 1.2.0) y haz commit
git commit -am "Versión 1.2.0"
# 2. Crea el tag y súbelo
git tag v1.2.0
git push origin main v1.2.0
```

GitHub Actions (`.github/workflows/build.yml`) compila, corre los tests, arma el instalador y
publica el release `v1.2.0` con `SimpleMatrix-Setup.exe`. Si el tag no coincide con la versión
de `Cargo.toml`, falla a propósito. En cada push a `main` también compila y deja el instalador
como artefacto del workflow, sin publicar release.

## Cómo funciona

- **Modo ASIO:** el driver abre el ASIO real de la interfaz y corre dentro de su callback:
  las muestras de la interfaz llegan al DAW sin buffers extra.
- **Modo Windows:** para interfaces sin ASIO; un reloj interno marca el ritmo (~20-30 ms extra).
- **Aplicaciones:** captura por proceso de Windows 10 2004+ (`AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`),
  incluyendo los procesos hijos (Chrome, Opera...).
- Los dispositivos de Windows (WASAPI compartido) van por buffers circulares con corrección
  de deriva de reloj (~10 ms).
- Los cables virtuales (toda salida cuyo nombre contenga "cable") se abren en modo exclusivo
  (PCM de 24/16 bits a la frecuencia del DAW): no pasan por el mezclador de Windows y la
  transmisión de pantalla completa de Discord (captura de procesos que excluye a Discord) no los
  vuelve a captar. Si falla (frecuencia distinta a la de Windows, dispositivo en uso, modo
  exclusivo desactivado), se usa el modo compartido.
- La app y el driver se comunican por memoria compartida (`Local\SimpleMatrix_v1`):
  medidores, volumen/mute en vivo y "Aplicar en el DAW" (`kAsioResetRequest`).
- **Aviso de versión nueva** (`app/src/actualizar.rs`): al abrir la ventana se hace un `HEAD` con
  WinHTTP a `github.com/Buronn/simple-matrix/releases/latest` y se lee la redirección
  (`.../tag/vX.Y.Z`), sin API ni JSON. Sin internet no muestra nada.
  `cargo test --release -p simple-matrix-app -- --ignored` prueba la consulta y la descarga reales.
- **Actualizar desde la ventana:** descarga `releases/download/vX.Y.Z/SimpleMatrix-Setup.exe` con
  WinHTTP a `%TEMP%\SimpleMatrix-Actualizar-X.Y.Z.exe` (sin navegador: no queda marcado como
  descargado de internet, así que no aparece SmartScreen) y lo abre con
  `/SILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /ACTUALIZAR`. Con `/ACTUALIZAR`, el
  instalador vuelve a abrir la app al terminar (`[Run]` + `DesdeLaApp` en `simplematrix.iss`).
  No se permite con el DAW abierto, porque tiene cargada la DLL del driver.
- **Ícono del .exe:** `app/build.rs` dibuja el ícono (`app/src/icono.rs`, el mismo de la ventana)
  en varios tamaños, arma el `.ico` y lo mete en `SimpleMatrix.exe` con `embed-resource`, junto
  con los datos de versión. Sin esto, la barra de tareas y los accesos directos muestran el
  ícono genérico de Windows.
- **Segundo plano** (`app/src/bandeja.rs`): un hilo con una ventana invisible
  (`SimpleMatrixBandeja`) pone el ícono junto al reloj y recibe sus clics.
  - Al cerrar con "Mantener en segundo plano", la ventana **se minimiza y se quita de la barra
    de tareas y de Alt+Tab** (`WS_EX_TOOLWINDOW` + `ITaskbarList::DeleteTab`), y dibuja una vez
    por segundo. No se oculta con `SW_HIDE`: con la ventana oculta, eframe se queda esperando un
    cuadro que Windows nunca dibuja y gasta un núcleo de la CPU.
  - "Abrir al iniciar Windows" escribe `"...\SimpleMatrix.exe" --bandeja` en
    `HKCU\...\CurrentVersion\Run`. Las demás opciones van en `HKCU\Software\Simple Matrix`
    (son de este PC: no van en `config.toml` ni en lo que se exporta).
  - Si se abre una segunda copia, le pide a la primera que muestre su ventana.
  - Al recibir `WM_ENDSESSION` (Windows se apaga, o el instalador cierra la app) sale de inmediato.
    El instalador lo usa para cerrar la copia en segundo plano antes de instalar o desinstalar.
- **La ventana** (`app/src/tema.rs`, `app/src/vista.rs`):
  - Tema oscuro y claro (sigue a Windows, o el que se elija en Opciones: valor `Tema` en
    `HKCU\Software\Simple Matrix`). Fuentes Segoe UI, Segoe UI Semibold y Segoe UI Symbol, leídas
    de `C:\Windows\Fonts` (si faltan, quedan las de egui).
  - Fondo translúcido: acrílico (`DWMWA_SYSTEMBACKDROP_TYPE`) en Windows 11 22H2+, y
    `SetWindowCompositionAttribute` con `ACCENT_ENABLE_BLURBEHIND` en Windows 10. Si falla, los
    colores quedan sólidos.
  - Sin la barra de título de Windows (`with_decorations(false)`): con el fondo translúcido de
    Windows 10 se dibuja mal. La barra de arriba hace de barra de título (arrastrar, doble clic,
    minimizar/maximizar/cerrar) y los bordes cambian el tamaño con `ViewportCommand::BeginResize`.
  - Redibujo: 30 por segundo solo mientras los medidores se mueven; 150 ms con el DAW sonando en
    silencio o un cambio sin guardar; 500 ms el resto del tiempo (además de cada movimiento del
    mouse). Pocos tamaños de letra, porque cada uno ocupa memoria en el atlas de egui.
- **Idiomas** (`common/src/idioma.rs`): inglés (principal) y español. Se usa el idioma de Windows
  (`GetUserDefaultUILanguage`), salvo que se elija otro en Opciones (`Idioma` = `en`/`es` en
  `HKCU\Software\Simple Matrix`; el driver lee lo mismo para sus avisos).
  - Todo texto visible va con `tr!("English", "Español")`; con `{variables}`,
    `tr!(fmt "Hello {n}", "Hola {n}")` (devuelve `String`).
  - El instalador elige inglés o español según Windows e instala `README.txt` (inglés) y
    `LEEME.txt` (español).
- Configuración: `%APPDATA%\SimpleMatrix\config.toml`. Log: `%APPDATA%\SimpleMatrix\log.txt`.
  - Si `config.toml` no se puede leer, el driver usa la predeterminada sin tocar el archivo
    (así un driver viejo no rompe la configuración de una app nueva). La app lo renombra a
    `config.toml.viejo` y avisa en la ventana.
  - Exportar/importar usa el mismo formato. Al importar se mantienen la interfaz (si la del
    archivo no está instalada) y el DAW elegido (`config::importar`).
  - `common/tests/config-1.1.0.toml` es una configuración de la 1.1.0 que los tests cargan
    siempre: no la cambies. Si una versión nueva cambia el formato, agrega otro archivo.
