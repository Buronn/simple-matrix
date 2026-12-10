# Reglas de desarrollo de Simple Matrix

Driver ASIO (`driver/`) + ventana de configuración (`app/`) + código compartido (`common/`).
Lo usan personas sin conocimientos técnicos (el autor y sus amigos), con REAPER, Studio One y otros DAW.

## Idioma

- Lo de GitHub va en **inglés** por defecto, para llegar a más gente: `README.md`, commits, tags,
  títulos de releases y el workflow (`.github/`). La versión en español va en `README.es.md`.
- El texto en español (ventana, `LEEME.txt`, `README.es.md`, mensajes de error) va en
  **español neutro**: tuteo ("puedes", "elige"), nunca voseo ("podés", "elegí") ni modismos rioplatenses.
- La ventana tiene que entenderse sin leer un manual: frases cortas y nombres de cosas reales
  ("Guitarra", "Discord"), no términos técnicos.

## Versiones y releases

- La versión está **solo** en `Cargo.toml` → `[workspace.package] version`. No escribirla en ningún otro lado
  (la app usa `env!("CARGO_PKG_VERSION")`, el instalador la recibe de `build.ps1`).
- Versionado semántico:
  - **patch** (1.1.1): arreglos sin cambios visibles;
  - **minor** (1.2.0): funciones nuevas;
  - **major** (2.0.0): cambios que rompen la configuración o la compatibilidad app↔driver.
- Para publicar:
  1. Subir la versión en `Cargo.toml`.
  2. Commit.
  3. `git tag vX.Y.Z`.
  4. `git push origin main vX.Y.Z`.

  La pipeline (`.github/workflows/build.yml`) compila, corre los tests y publica el release con
  `SimpleMatrix-Setup.exe`. El tag tiene que coincidir con `Cargo.toml` o la pipeline falla.
- El nombre del instalador es siempre `SimpleMatrix-Setup.exe` (sin versión), para que el link
  `releases/latest/download/SimpleMatrix-Setup.exe` no cambie nunca.
- Publicar un release solo cuando el usuario lo pida. Antes, revisar que `gh run list` termine en `success`.

## Antes de cada commit

1. `cargo build --release` sin errores ni warnings nuevos.
2. `cargo test --release`.
3. Si cambió la ventana: abrirla y mirarla.
   - Usar `SIMPLEMATRIX_DEV=1` para abrir una segunda ventana aunque la del usuario esté abierta.
   - Usar un `APPDATA` temporal con una **copia** de la configuración, para no tocar la real.
4. Si cambió el driver o el audio: probarlo con un host de prueba que cargue la DLL.
   - Configuración temporal en modo "dispositivo de Windows".
   - **No** mandar audio de prueba a `CABLE Input`, porque llega al micrófono de Discord del usuario.
5. `.\build.ps1` tiene que generar el instalador.

## Compatibilidad (no romper instalaciones existentes)

- **`config.toml`**: todo campo nuevo lleva `#[serde(default)]`. Nunca renombrar ni quitar campos
  o valores de enums sin migración: una configuración vieja tiene que seguir cargando igual.
- **Memoria compartida `Local\SimpleMatrix_v1`** (`common/src/shared.rs`): solo agregar campos al **final**
  del struct. Si hay que cambiar algo existente, cambiar el nombre a `_v2`.
  - Una app nueva puede convivir con un driver viejo cargado en el DAW, y al revés.
- **CLSID del driver, AppId del instalador y nombre "Simple Matrix"**: no se cambian nunca. Si cambian,
  el DAW pierde el driver y las instalaciones se duplican.
- **`routing_hash`** solo debe cambiar con cosas que obligan a reiniciar el audio del DAW.
  - Volumen, mute, `envios` y `daw` quedan fuera.
  - Si no, aparece "Aplicar en el DAW" sin motivo.

## Reglas técnicas

- **Latencia cero en la interfaz**: en modo ASIO, el audio de la interfaz se copia dentro del callback del
  driver real, sin buffers extra. Los buffers circulares son solo para dispositivos y aplicaciones de Windows.
- **El callback de audio no bloquea**: nada de locks, archivos, logs, COM ni memoria nueva dentro de
  `bufferSwitch`. Ahí solo atómicos y buffers ya reservados.
- **Sin dependencias en la PC del usuario**:
  - El runtime de C va estático (`.cargo/config.toml`, `+crt-static`).
  - Comprobar que `simple_matrix.dll` y `SimpleMatrix.exe` no importen `VCRUNTIME140.dll`.
- **Errores visibles**: si algo falla (dispositivo desconectado, aplicación cerrada), el driver sigue
  sonando con silencio, reintenta solo, escribe en `%APPDATA%\SimpleMatrix\log.txt` y muestra el
  aviso en la ventana. Nunca debe colgar el DAW.
- **Fuente de egui**: algunos símbolos se ven como cuadrados (●, →). Dibujar formas con el painter o usar texto simple (`>`).
- Proyecto compatible con Windows 10 (19041+) y 11, x64.

## Documentación

- Funciones nuevas para el usuario: actualizar `README.txt` y `LEEME.txt` (lo que lee el usuario) y, si aplica, la
  sección "4. Así lo configuras en tu DAW" (`app/src/guia.rs`) con los pasos para REAPER y Studio One.
- Detalles técnicos o de compilación: actualizar `README.md` (inglés) y `README.es.md` (español) juntos.
