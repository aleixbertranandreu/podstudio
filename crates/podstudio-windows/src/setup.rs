//! `podstudio setup`: adds and removes the two optional parts that go inside Windows, as
//! administrator. It explains what it's going to do and asks, unless it gets `--yes`: then it
//! was already asked, by the installer.
//!
//! - The driver, which noise control and the headphones' settings need.
//! - The sound component, for Spatial Audio and the equalizer.
//!
//! The app may be in a folder where anything running as the user can write. So this only takes the
//! files it was built with, by their hash, and uses copies where only administrators can write.
//!
//! What was there before is kept in the registry, where only administrators can write, and put
//! back when they're removed.

use crate::components::{APO_MODE_EFFECT, PODSTUDIO_APO_CLSID};
use podstudio_core::{DriverBlock, Lang};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::LazyLock;
use std::time::Duration;
use windows::core::{s, w, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DiInstallDriverW, DiUninstallDriverW, SetupUninstallOEMInfW, DIINSTALLDRIVER_FLAGS,
    DIUNINSTALLDRIVER_FLAGS, SUOI_FORCEDELETE,
};
use windows::Win32::Foundation::{
    CloseHandle, FreeLibrary, BOOL, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE, HWND, LUID,
};
use windows::Win32::Security::Cryptography::{
    BCryptHash, CertAddEncodedCertificateToStore, CertCloseStore, CertDeleteCertificateFromStore,
    CertFindCertificateInStore, CertOpenStore, BCRYPT_SHA256_ALG_HANDLE, CERT_FIND_SUBJECT_STR_W,
    CERT_OPEN_STORE_FLAGS, CERT_QUERY_ENCODING_TYPE, CERT_STORE_ADD_REPLACE_EXISTING,
    CERT_STORE_PROV_SYSTEM_W, CERT_SYSTEM_STORE_LOCAL_MACHINE, HCERTSTORE, HCRYPTPROV_LEGACY,
    X509_ASN_ENCODING,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_BACKUP_NAME,
    SE_PRIVILEGE_ENABLED, SE_RESTORE_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
use windows::Win32::System::Com::{
    CoInitializeEx, CoInitializeSecurity, CoTaskMemFree, COINIT_MULTITHREADED, EOAC_NONE,
    RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IDENTIFY,
};
use windows::Win32::System::Console::FreeConsole;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_FLAGS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegGetValueW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, REG_DWORD, REG_MULTI_SZ, REG_NONE,
    REG_OPTION_BACKUP_RESTORE, REG_OPTION_VOLATILE, REG_SZ, REG_VALUE_TYPE,
    REG_OPEN_CREATE_OPTIONS, REG_OPTION_NON_VOLATILE, RRF_RT_REG_DWORD,
};
use windows::Win32::System::Restore::{RESTOREPOINTINFOW, STATEMGRSTATUS};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
    StartServiceW, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS,
    SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STOP,
    SERVICE_STOPPED,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, IsUserAnAdmin, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK,
    MB_SETFOREGROUND, MB_YESNO,
};

/// In `OWN_KEY`, from before anything of the driver is changed until it's all undone.
const DRIVER_MARK: &str = "Driver";
const TEST_MARK: &str = "TestSigning";
const OWN_KEY: &str = r"SOFTWARE\PodStudio";
/// Why the driver couldn't be installed the last time, for the app to say it.
const DRIVER_ERROR: &str = "DriverError";
/// Windows forgets this key when it restarts.
const RESTART_KEY: &str = r"SOFTWARE\PodStudio\Restart";
const SOUND_BACKUP: &str = r"SOFTWARE\PodStudio\Sound";
const AUDIO_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio";
const PROTECTED: &str = "DisableProtectedAudioDG";
/// The name in the certificate of `packaging/windows/sign-test.ps1`.
const CERTIFICATE: &str = "PodStudio Community Test Signing";
/// The effects of an output: `PKEY_MFX_ProcessingModes_Supported_For_Streaming`, which says when
/// ours applies, and `PKEY_AudioEndpoint_Disable_SysFx`, which turns them all off.
const MODES: &str = "{d3993a3f-99c2-4402-b5ec-a92a0367664b},6";
const DISABLED: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";
/// `AUDIO_SIGNALPROCESSINGMODE_DEFAULT`
const DEFAULT_MODE: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";

type Outcome = Result<(), String>;

/// How the installer learns what happened.
const FAILED: u8 = 1;
const NOT_NOW: u8 = 2;

enum Done {
    Yes(String),
    /// The user said no.
    Declined,
}

/// Who it talks to.
#[derive(Clone, Copy)]
struct Talk {
    lang: Lang,
    /// With `--yes` it only writes. Otherwise it opens Windows' own message boxes.
    quiet: bool,
}

impl Talk {
    fn open(self, text: &str, style: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE) -> bool {
        let text = HSTRING::from(text);
        let style = style | MB_SETFOREGROUND;
        unsafe { MessageBoxW(HWND::default(), &text, w!("PodStudio"), style) == IDYES }
    }

    /// Only a clear yes counts.
    fn agrees(self, text: &str) -> bool {
        if self.quiet {
            println!("{text}\n");
            return true;
        }
        self.open(text, MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING)
    }

    fn tell(self, text: &str, fine: bool) {
        if self.quiet {
            println!("{text}");
        } else {
            self.open(text, MB_OK | if fine { MB_ICONINFORMATION } else { MB_ICONERROR });
        }
    }
}

/// Runs what comes after `podstudio setup`, and returns what the program ends with.
pub fn run(args: &[String]) -> u8 {
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    let quiet = args.last() == Some(&"--yes");
    if quiet {
        args.pop();
    }
    let talk = Talk { lang: Lang::system(), quiet };
    let lang = talk.lang;
    // For the installer: whether there's any use in offering the driver, and why not.
    if args[..] == ["driver", "check"] {
        return driver_block().map_or(0, |why| 10 + why as u8);
    }
    if !quiet {
        // The one that Windows opens for it, which has nothing to show.
        unsafe {
            let _ = FreeConsole();
        }
    }
    let done = if unsafe { !IsUserAnAdmin().as_bool() } {
        Err(say(
            lang,
            "This needs to run as administrator.",
            "Esto necesita permisos de administrador.",
            "Això necessita permisos d'administrador.",
        ))
    } else {
        match args[..] {
            ["driver"] => install_driver(talk),
            ["driver", "remove"] => remove_driver(lang),
            ["sound", "remove"] => remove_sound(lang),
            ["sound", endpoint] => install_sound(talk, endpoint),
            // For the uninstaller.
            ["remove"] => remove_all(lang),
            _ => Err("podstudio setup <driver [check] | sound <output> | remove> [remove] [--yes]".into()),
        }
    };
    match done {
        Ok(Done::Yes(text)) => {
            if !text.is_empty() {
                talk.tell(&text, true);
            }
            0
        }
        Ok(Done::Declined) => NOT_NOW,
        Err(why) => {
            talk.tell(&why, false);
            FAILED
        }
    }
}

fn say(lang: Lang, en: &str, es: &str, ca: &str) -> String {
    match lang {
        Lang::En => en,
        Lang::Es => es,
        Lang::Ca => ca,
    }
    .into()
}

fn not_here(lang: Lang) -> String {
    say(
        lang,
        "It isn't in this version of PodStudio. It comes in the test package.",
        "No está en esta versión de PodStudio. Viene en el paquete de pruebas.",
        "No és en aquesta versió de PodStudio. Ve al paquet de proves.",
    )
}

fn nothing_done(lang: Lang) -> String {
    say(lang, "Nothing was changed.", "No se ha cambiado nada.", "No s'ha canviat res.")
}

/// `C:\Windows\System32`. From Windows, not from a variable that the user could have changed.
static SYSTEM32: LazyLock<PathBuf> = LazyLock::new(|| {
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    PathBuf::from(String::from_utf16_lossy(buf.get(..len).unwrap_or_default()))
});

/// One of Windows' own programs, with none of the user's variables.
fn system(program: &str) -> Command {
    let windows = SYSTEM32.parent().unwrap_or(&SYSTEM32);
    let mut command = Command::new(SYSTEM32.join(program));
    command
        .current_dir(&*SYSTEM32)
        .env_clear()
        .env("SystemRoot", windows)
        .env("windir", windows)
        .env("PATH", &*SYSTEM32)
        .env("TEMP", windows.join("Temp"))
        .env("TMP", windows.join("Temp"))
        .env("PSModulePath", SYSTEM32.join(r"WindowsPowerShell\v1.0\Modules"));
    command
}

fn check(what: &str, status: io::Result<ExitStatus>, fine: &[i32]) -> Outcome {
    match status {
        Ok(s) if s.code().is_some_and(|c| fine.contains(&c)) => Ok(()),
        Ok(s) => Err(format!("{what}: {s}")),
        Err(err) => Err(format!("{what}: {err}")),
    }
}

/// `name=sha256` of each file of the optional parts, with `;` between them. Only the test
/// package has them: see `packaging/windows/sign-test.ps1`.
const PARTS: Option<&str> = option_env!("PODSTUDIO_PARTS");
const DRIVER: [&str; 4] =
    ["PodStudioAAP.inf", "PodStudioAAP.sys", "PodStudioAAP.cat", "PodStudioTest.cer"];
const COMPONENT: &str = "PodStudioAPO.dll";

fn expected(name: &str) -> Option<&'static str> {
    hash_in(PARTS?, name)
}

/// Like file names here, in capitals or not: the catalog's comes in lower case.
fn hash_in<'a>(parts: &'a str, name: &str) -> Option<&'a str> {
    let mut all = parts.split(';').filter_map(|part| part.split_once('='));
    all.find(|(file, _)| file.eq_ignore_ascii_case(name)).map(|(_, hash)| hash)
}

fn beside(path: &str) -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name(path)).filter(|file| file.exists())
}

/// Whether the driver comes with this version.
pub fn has_driver() -> bool {
    DRIVER.iter().all(|name| expected(name).is_some())
}

/// What keeps the driver from working here, which can be known without trying.
pub fn driver_block() -> Option<DriverBlock> {
    use crate::components::read_hklm_sz;
    const WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    const MACHINE: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    const SECURE_BOOT: &str = r"SYSTEM\CurrentControlSet\Control\SecureBoot\State";
    let build = read_hklm_sz(WINDOWS, "CurrentBuildNumber").and_then(|n| n.parse::<u32>().ok());
    let arm = read_hklm_sz(MACHINE, "PROCESSOR_ARCHITECTURE").is_some_and(|m| m.contains("ARM"));
    if arm || build.is_some_and(|n| n < 19041) {
        Some(DriverBlock::System)
    } else if number(SECURE_BOOT, "UEFISecureBootEnabled") == Some(1) {
        Some(DriverBlock::SecureBoot)
    } else if DRIVER.iter().any(|name| beside(&format!(r"driver\{name}")).is_none()) {
        Some(DriverBlock::Files)
    } else {
        None
    }
}

fn explain(lang: Lang, why: DriverBlock) -> String {
    match why {
        DriverBlock::System => say(
            lang,
            "The driver needs Windows 10 version 2004 or later, on an Intel or AMD processor.",
            "El controlador necesita Windows 10 versión 2004 o posterior, en un procesador Intel o AMD.",
            "El controlador necessita Windows 10 versió 2004 o posterior, en un processador Intel o AMD.",
        ),
        DriverBlock::SecureBoot => say(
            lang,
            "Secure Boot is on, and with it Windows never loads this driver. It's turned off in the computer's firmware settings (BIOS).",
            "El arranque seguro está activado, y con él Windows nunca carga este controlador. Se desactiva en los ajustes del firmware del ordenador (BIOS).",
            "L'arrencada segura està activada, i amb ella Windows mai carrega aquest controlador. Es desactiva als ajustos del firmware de l'ordinador (BIOS).",
        ),
        DriverBlock::Files => say(
            lang,
            "The driver's files aren't there. Maybe the antivirus took them: look at its history.",
            "Faltan los archivos del controlador. Quizá los quitó el antivirus: mira su historial.",
            "Falten els fitxers del controlador. Potser els ha tret l'antivirus: mira'n l'historial.",
        ),
    }
}

/// The same for the sound component.
pub fn has_sound() -> bool {
    expected(COMPONENT).is_some() && beside(&format!(r"apo\{COMPONENT}")).is_some()
}

fn sha256(data: &[u8]) -> Result<String, String> {
    let mut hash = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) }
        .ok()
        .map_err(|e| e.to_string())?;
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Where the parts go: only administrators can write in it.
pub(crate) fn safe_folder() -> Result<PathBuf, String> {
    let programs = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, HANDLE::default())
            .map_err(|e| e.to_string())?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        text.map_err(|e| e.to_string())?
    };
    Ok(Path::new(&programs).join("PodStudio"))
}

/// Copies a file that came with the app, if it's the one this was built with. What's written is
/// what was checked, even if the file changes meanwhile.
fn bring(from: &str, folder: &Path) -> Result<PathBuf, String> {
    let name = from.rsplit('\\').next().unwrap_or(from);
    let source = beside(from).ok_or(format!("{from}: ?"))?;
    let data = std::fs::read(&source).map_err(|e| format!("{}: {e}", source.display()))?;
    if expected(name).is_none_or(|hash| !hash.eq_ignore_ascii_case(&sha256(&data).unwrap_or_default())) {
        return Err(format!("{}: SHA-256 ≠", source.display()));
    }
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let copy = folder.join(name);
    let mut last = String::new();
    // The sound engine may take a moment to let go of the old one.
    for _ in 0..20 {
        match std::fs::write(&copy, &data) {
            Ok(()) => return Ok(copy),
            Err(err) => last = format!("{}: {err}", copy.display()),
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err(last)
}

/* ── The driver ──────────────────────────────────────── */

fn install_driver(talk: Talk) -> Result<Done, String> {
    let lang = talk.lang;
    if !has_driver() {
        return Err(not_here(lang));
    }
    if let Some(why) = driver_block() {
        return Err(format!("{}\n\n{}", explain(lang, why), nothing_done(lang)));
    }
    if !talk.agrees(&say(
        lang,
        "Install PodStudio's driver? It's experimental.\n\n\
         It lets PodStudio change the noise control and the settings of your headphones.\n\n\
         - It runs inside Windows: if it fails, the computer can stop with a blue screen. Save your work.\n\
         - Microsoft hasn't signed it, so Windows goes into test mode. It accepts other drivers signed this way too, shows it in a corner of the desktop, and some games with anti-cheat don't start.\n\
         - If the disk is encrypted with BitLocker, have its recovery key at hand: aka.ms/myrecoverykey\n\n\
         PodStudio makes a restore point first, if Windows lets it.",
        "¿Instalar el controlador de PodStudio? Es experimental.\n\n\
         Permite que PodStudio cambie el control de ruido y los ajustes de tus auriculares.\n\n\
         - Funciona dentro de Windows: si falla, el ordenador puede pararse con un pantallazo azul. Guarda tu trabajo.\n\
         - Microsoft no lo ha firmado, así que Windows pasa a modo de prueba. Acepta también otros controladores firmados así, lo muestra en una esquina del escritorio, y algunos juegos con sistema antitrampas no se abren.\n\
         - Si el disco está cifrado con BitLocker, ten a mano su clave de recuperación: aka.ms/myrecoverykey\n\n\
         Antes, PodStudio crea un punto de restauración, si Windows lo permite.",
        "Vols instal·lar el controlador de PodStudio? És experimental.\n\n\
         Permet que PodStudio canviï el control de soroll i els ajustos dels teus auriculars.\n\n\
         - Funciona dins de Windows: si falla, l'ordinador es pot aturar amb una pantalla blava. Desa la feina.\n\
         - Microsoft no l'ha signat, així que Windows passa a mode de prova. Accepta també altres controladors signats així, ho mostra en un racó de l'escriptori, i alguns jocs amb sistema antitrampes no s'obren.\n\
         - Si el disc està xifrat amb BitLocker, tingues a mà la clau de recuperació: aka.ms/myrecoverykey\n\n\
         Abans, PodStudio crea un punt de restauració, si Windows ho permet.",
    )) {
        return Ok(Done::Declined);
    }

    let own = open(OWN_KEY)?;
    delete(&own, DRIVER_ERROR);
    let saved = restore_point();
    let folder = safe_folder()?.join("driver-setup");
    let already = get(&own, DRIVER_MARK).is_some();
    let result = add_driver(&folder);
    // Windows keeps its own copy.
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_dir(safe_folder()?);
    let restart = match result {
        Ok(restart) => restart,
        Err(why) => {
            let _ = set(&own, DRIVER_ERROR, REG_SZ, &wide(&[&why]));
            if !already {
                // Not half of it: trusting the certificate, or test mode, for nothing.
                take_out_driver(&own).and_then(|()| leave_test_mode(&own)).map_err(|e| format!("{why}\n{e}"))?;
                return Err(format!("{why}\n\n{}", nothing_done(lang)));
            }
            return Err(why);
        }
    };
    let mut text = if restart {
        say(
            lang,
            "The driver is copied. Restart the computer, and connect your headphones.",
            "El controlador está copiado. Reinicia el ordenador y conecta los auriculares.",
            "El controlador està copiat. Reinicia l'ordinador i connecta els auriculars.",
        )
    } else {
        say(
            lang,
            "The driver is copied. Disconnect your headphones and connect them again.",
            "El controlador está copiado. Desconecta los auriculares y vuelve a conectarlos.",
            "El controlador està copiat. Desconnecta els auriculars i torna'ls a connectar.",
        )
    };
    if !saved {
        text += "\n\n";
        text += &say(
            lang,
            "Windows couldn't make a restore point.",
            "Windows no ha podido crear un punto de restauración.",
            "Windows no ha pogut crear un punt de restauració.",
        );
    }
    Ok(Done::Yes(text))
}

/// Returns whether it needs a restart.
fn add_driver(folder: &Path) -> Result<bool, String> {
    for name in DRIVER {
        bring(&format!(r"driver\{name}"), folder)?;
    }
    let own = open(OWN_KEY)?;
    set(&own, DRIVER_MARK, REG_DWORD, &1u32.to_le_bytes())?;
    let mut restart = !crate::components::is_test_signing_enabled();
    if restart {
        set(&own, TEST_MARK, REG_DWORD, &1u32.to_le_bytes())?;
        // Windows has no simpler way to change how it starts.
        check("bcdedit", system("bcdedit.exe").args(["/set", "testsigning", "on"]).status(), &[0])?;
    }
    let certificate = std::fs::read(folder.join("PodStudioTest.cer")).map_err(|e| e.to_string())?;
    for store in STORES {
        Store::open(store)?.add(&certificate)?;
    }
    let (inf, mut asks) = (HSTRING::from(folder.join("PodStudioAAP.inf").as_path()), BOOL(0));
    let added = unsafe {
        DiInstallDriverW(HWND::default(), &inf, DIINSTALLDRIVER_FLAGS(0), Some(&mut asks))
    };
    if let Err(err) = added {
        // It's copied, and there are no headphones yet to use it with.
        if err.code() != ERROR_NO_MORE_ITEMS.to_hresult() {
            return Err(format!("PodStudioAAP.inf: {} ({:#X})", err.message(), err.code().0));
        }
    }
    restart |= asks.as_bool();
    if restart {
        drop(create(RESTART_KEY, REG_OPTION_VOLATILE)?);
    }
    Ok(restart)
}

/// The system's list of who to trust, with the certificate of `packaging/windows/sign-test.ps1`.
const STORES: [&str; 2] = ["Root", "TrustedPublisher"];

struct Store(HCERTSTORE);

impl Drop for Store {
    fn drop(&mut self) {
        unsafe {
            let _ = CertCloseStore(self.0, 0);
        }
    }
}

impl Store {
    fn open(name: &str) -> Result<Self, String> {
        let wide = HSTRING::from(name);
        unsafe {
            CertOpenStore(
                CERT_STORE_PROV_SYSTEM_W,
                CERT_QUERY_ENCODING_TYPE(0),
                HCRYPTPROV_LEGACY::default(),
                CERT_OPEN_STORE_FLAGS(CERT_SYSTEM_STORE_LOCAL_MACHINE),
                Some(wide.as_ptr().cast()),
            )
        }
        .map(Self)
        .map_err(|e| format!("{name}: {}", e.message()))
    }

    fn add(&self, certificate: &[u8]) -> Outcome {
        unsafe {
            CertAddEncodedCertificateToStore(
                self.0,
                X509_ASN_ENCODING,
                certificate,
                CERT_STORE_ADD_REPLACE_EXISTING,
                None,
            )
        }
        .map_err(|e| format!("PodStudioTest.cer: {}", e.message()))
    }

    /// Takes out ours. Each version may have left its own.
    fn clean(&self) -> Outcome {
        let name = HSTRING::from(CERTIFICATE);
        unsafe {
            loop {
                let found = CertFindCertificateInStore(
                    self.0,
                    X509_ASN_ENCODING,
                    0,
                    CERT_FIND_SUBJECT_STR_W,
                    Some(name.as_ptr().cast()),
                    None,
                );
                if found.is_null() {
                    return Ok(());
                }
                CertDeleteCertificateFromStore(found).map_err(|e| e.message())?;
            }
        }
    }
}

/// Takes out the driver and the trust in its certificate.
fn take_out_driver(own: &Key) -> Outcome {
    let folder = SYSTEM32.with_file_name("INF");
    for name in published_names(&folder) {
        let path = HSTRING::from(folder.join(&name).as_path());
        unsafe {
            // From the headphones too, and from the list only if that fails.
            let gone = DiUninstallDriverW(HWND::default(), &path, DIUNINSTALLDRIVER_FLAGS(0), None);
            if folder.join(&name).exists() {
                SetupUninstallOEMInfW(&HSTRING::from(name.as_str()), SUOI_FORCEDELETE, None)
                    .ok()
                    .map_err(|e| format!("{name}: {}", gone.err().unwrap_or(e).message()))?;
            }
        }
    }
    for store in STORES {
        Store::open(store)?.clean()?;
    }
    delete(own, DRIVER_MARK);
    forget_restart();
    Ok(())
}

/// Windows' names for this driver, such as `oem12.inf`.
fn published_names(folder: &Path) -> Vec<String> {
    let Ok(files) = std::fs::read_dir(folder) else { return Vec::new() };
    files
        .flatten()
        .filter_map(|file| file.file_name().into_string().ok())
        .filter(|name| {
            let name = name.to_ascii_lowercase();
            name.starts_with("oem") && name.ends_with(".inf")
        })
        .filter(|name| std::fs::read(folder.join(name)).is_ok_and(|data| is_ours(&data)))
        .collect()
}

/// Whether it's the description of this driver. They come with one or two bytes per letter.
fn is_ours(inf: &[u8]) -> bool {
    let letters: Vec<u8> = inf.iter().filter(|b| **b != 0).map(u8::to_ascii_lowercase).collect();
    letters.windows(16).any(|w| w == b"podstudioaap.sys")
}

/// If it was this that turned it on.
fn leave_test_mode(own: &Key) -> Outcome {
    if get(own, TEST_MARK).is_some() {
        let off = system("bcdedit.exe").args(["/set", "testsigning", "off"]).status();
        check("bcdedit", off, &[0])?;
        delete(own, TEST_MARK);
    }
    Ok(())
}

fn remove_driver(lang: Lang) -> Result<Done, String> {
    let own = open(OWN_KEY)?;
    take_out_driver(&own)?;
    delete(&own, DRIVER_ERROR);
    let tested = get(&own, TEST_MARK).is_some();
    leave_test_mode(&own)?;
    Ok(Done::Yes(if tested {
        say(
            lang,
            "The driver is gone. Test mode ends when the computer restarts, and then you can turn Secure Boot on again.",
            "El controlador ya no está. El modo de prueba termina al reiniciar, y después ya puedes volver a activar el arranque seguro.",
            "El controlador ja no hi és. El mode de prova s'acaba en reiniciar, i després ja pots tornar a activar l'arrencada segura.",
        )
    } else {
        say(lang, "The driver is gone.", "El controlador ya no está.", "El controlador ja no hi és.")
    }))
}

/// Everything that PodStudio put inside Windows, if there's something.
fn remove_all(lang: Lang) -> Result<Done, String> {
    if number(OWN_KEY, DRIVER_MARK).is_some() {
        remove_driver(lang)?;
    }
    if !children(&open(SOUND_BACKUP)?).is_empty() {
        remove_sound(lang)?;
    }
    unsafe {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(OWN_KEY));
    }
    Ok(Done::Yes(String::new()))
}

/// For Windows to go back to, if something goes wrong. False if it can't, or if it's off.
fn restore_point() -> bool {
    const BEGIN: u32 = 100;
    const END: u32 = 101;
    const DRIVER_INSTALL: u32 = 10;
    type Set = unsafe extern "system" fn(*const RESTOREPOINTINFOW, *mut STATEMGRSTATUS) -> BOOL;
    unsafe {
        // Windows Server doesn't have it.
        let Ok(library) = LoadLibraryExW(w!("srclient.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
            return false;
        };
        let Some(call) = GetProcAddress(library, s!("SRSetRestorePointW")) else { return false };
        let call: Set = std::mem::transmute(call);
        // Its services answer through COM.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = CoInitializeSecurity(
            None,
            -1,
            None,
            None,
            RPC_C_AUTHN_LEVEL_PKT_PRIVACY,
            RPC_C_IMP_LEVEL_IDENTIFY,
            None,
            EOAC_NONE,
            None,
        );
        let mut info: RESTOREPOINTINFOW = std::mem::zeroed();
        info.dwEventType = windows::Win32::System::Restore::RESTOREPOINTINFO_EVENT_TYPE(BEGIN);
        info.dwRestorePtType = windows::Win32::System::Restore::RESTOREPOINTINFO_TYPE(DRIVER_INSTALL);
        let mut name = [0u16; 256];
        for (to, from) in name.iter_mut().zip("PodStudio".encode_utf16()) {
            *to = from;
        }
        info.szDescription = name;
        let mut status: STATEMGRSTATUS = std::mem::zeroed();
        let made = call(&info, &mut status).as_bool();
        if made {
            info.dwEventType = windows::Win32::System::Restore::RESTOREPOINTINFO_EVENT_TYPE(END);
            info.llSequenceNumber = status.llSequenceNumber;
            let _ = call(&info, &mut status);
        }
        made
    }
}

/* ── The sound component ─────────────────────────────── */

/// `{0.0.0.00000000}.{guid}` is the output `{guid}`.
fn output_guid(endpoint: &str) -> Option<&str> {
    let guid = endpoint.strip_prefix("{0.0.0.00000000}.")?;
    let inside = guid.strip_prefix('{')?.strip_suffix('}')?;
    let right = inside.len() == 36 && inside.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    right.then_some(guid)
}

fn effects_key(guid: &str) -> String {
    format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\{guid}\FxProperties"
    )
}

fn install_sound(talk: Talk, endpoint: &str) -> Result<Done, String> {
    let lang = talk.lang;
    if !has_sound() {
        return Err(not_here(lang));
    }
    let guid = output_guid(endpoint).ok_or(format!("{endpoint}: ?"))?;
    if !talk.agrees(&say(
        lang,
        "Install Spatial Audio and the equalizer? They're experimental.\n\n\
         They work inside Windows' sound engine, and only on your headphones.\n\n\
         Microsoft hasn't signed them, so Windows has to accept components like this one from any app. Some apps with protected music or films may then refuse to play.\n\n\
         The sound stops for a few seconds now. Everything is put back when they're removed.",
        "¿Instalar el audio espacial y el ecualizador? Son experimentales.\n\n\
         Funcionan dentro del motor de sonido de Windows, y solo en tus auriculares.\n\n\
         Microsoft no los ha firmado, así que Windows tiene que aceptar componentes como este de cualquier aplicación. Algunas con música o películas protegidas quizá dejen de reproducirlas.\n\n\
         El sonido se para ahora unos segundos. Al quitarlos, todo vuelve a como estaba.",
        "Vols instal·lar l'àudio espacial i l'equalitzador? Són experimentals.\n\n\
         Funcionen dins del motor de so de Windows, i només als teus auriculars.\n\n\
         Microsoft no els ha signat, així que Windows ha d'acceptar components com aquest de qualsevol aplicació. Algunes amb música o pel·lícules protegides potser deixin de reproduir-les.\n\n\
         El so s'atura ara uns segons. En treure'ls, tot torna a com estava.",
    )) {
        return Ok(Done::Declined);
    }
    take_privileges()?;
    let result = with_sound_stopped(|| {
        let dll = bring(&format!(r"apo\{COMPONENT}"), &safe_folder()?)?;
        crate::sound::make(&dll.with_file_name(crate::sound::SHARED_FILE))?;
        ask_library(&dll, s!("DllRegisterServer"))?;

        let sound = open(SOUND_BACKUP)?;
        replace(&open(AUDIO_KEY)?, &sound, PROTECTED, REG_DWORD, &1u32.to_le_bytes())?;
        let (effects, backup) = (open(&effects_key(guid))?, open(&format!(r"{SOUND_BACKUP}\{guid}"))?);
        replace(&effects, &backup, DISABLED, REG_DWORD, &0u32.to_le_bytes())?;
        replace(&effects, &backup, MODES, REG_MULTI_SZ, &wide(&[DEFAULT_MODE, ""]))?;
        replace(&effects, &backup, APO_MODE_EFFECT, REG_SZ, &wide(&[PODSTUDIO_APO_CLSID]))
    });
    if let Err(why) = result {
        // Half of it would leave the headphones without sound.
        let _ = with_sound_stopped(put_back);
        return Err(format!("{why}\n\n{}", nothing_done(lang)));
    }
    Ok(Done::Yes(say(
        lang,
        "Installed. Choose the sound in PodStudio. If something sounds wrong, remove it there.",
        "Instalados. Elige el sonido en PodStudio. Si algo suena mal, quítalos desde ahí.",
        "Instal·lats. Tria el so a PodStudio. Si alguna cosa sona malament, treu-los des d'allà.",
    )))
}

fn remove_sound(lang: Lang) -> Result<Done, String> {
    take_privileges()?;
    with_sound_stopped(put_back)?;
    Ok(Done::Yes(say(
        lang,
        "Gone. Windows' sound is as it was.",
        "Ya no está. El sonido de Windows vuelve a ser el de antes.",
        "Ja no hi és. El so de Windows torna a ser el d'abans.",
    )))
}

/// Libraries know how to write themselves in the registry, and how to leave it.
fn ask_library(path: &Path, what: PCSTR) -> Outcome {
    // What it needs comes from Windows, or from its own folder.
    let from = LOAD_LIBRARY_FLAGS(LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR.0 | LOAD_LIBRARY_SEARCH_SYSTEM32.0);
    let fail = |why: String| format!("{}: {why}", path.display());
    unsafe {
        let library = LoadLibraryExW(&HSTRING::from(path), None, from).map_err(|e| fail(e.message()))?;
        let done = match GetProcAddress(library, what) {
            Some(call) => {
                let call: unsafe extern "system" fn() -> windows::core::HRESULT = std::mem::transmute(call);
                call().ok().map_err(|e| fail(e.message()))
            }
            None => Err(fail("?".into())),
        };
        let _ = FreeLibrary(library);
        done
    }
}

/// Leaves the sound as it was before the component.
fn put_back() -> Outcome {
    let sound = open(SOUND_BACKUP)?;
    for guid in children(&sound) {
        let (effects, backup) = (open(&effects_key(&guid))?, open(&format!(r"{SOUND_BACKUP}\{guid}"))?);
        for name in [APO_MODE_EFFECT, MODES, DISABLED] {
            restore(&effects, &backup, name)?;
        }
    }
    restore(&open(AUDIO_KEY)?, &sound, PROTECTED)?;
    drop(sound);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(SOUND_BACKUP));
    }
    let folder = safe_folder()?;
    let dll = folder.join(COMPONENT);
    if dll.exists() {
        let _ = ask_library(&dll, s!("DllUnregisterServer"));
    }
    for file in [dll, folder.join(crate::sound::SHARED_FILE)] {
        // The app lets go of it when it sees that the component is gone.
        for _ in 0..20 {
            if std::fs::remove_file(&file).is_ok() || !file.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if file.exists() {
            // Some program still has it open: when the computer restarts.
            let path = HSTRING::from(file.as_path());
            unsafe {
                let _ = MoveFileExW(&path, PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
            }
        }
    }
    // Only if nothing else is there.
    let _ = std::fs::remove_dir(&folder);
    Ok(())
}

/// The sound engine reads all this when it starts, and has the component open meanwhile.
fn with_sound_stopped(change: impl FnOnce() -> Outcome) -> Outcome {
    let sound = Service::open("Audiosrv")?;
    // If it was already stopped, or doesn't want to, the change can still be made.
    let _ = sound.stop();
    let done = change();
    done.and(sound.start())
}

struct Service {
    manager: SC_HANDLE,
    handle: SC_HANDLE,
    name: String,
}

impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.handle);
            let _ = CloseServiceHandle(self.manager);
        }
    }
}

impl Service {
    fn open(name: &str) -> Result<Self, String> {
        let fail = |e: windows::core::Error| format!("{name}: {}", e.message());
        unsafe {
            let manager =
                OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT).map_err(fail)?;
            let access = SERVICE_STOP | SERVICE_START | SERVICE_QUERY_STATUS;
            match OpenServiceW(manager, &HSTRING::from(name), access) {
                Ok(handle) => Ok(Self { manager, handle, name: name.into() }),
                Err(err) => {
                    let _ = CloseServiceHandle(manager);
                    Err(fail(err))
                }
            }
        }
    }

    fn fail(&self, err: windows::core::Error) -> String {
        format!("{}: {}", self.name, err.message())
    }

    fn state(&self) -> Result<SERVICE_STATUS_CURRENT_STATE, String> {
        let mut status = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(self.handle, &mut status) }.map_err(|e| self.fail(e))?;
        Ok(status.dwCurrentState)
    }

    fn wait(&self, wanted: SERVICE_STATUS_CURRENT_STATE) -> Outcome {
        for _ in 0..120 {
            if self.state()? == wanted {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(format!("{}: ?", self.name))
    }

    fn stop(&self) -> Outcome {
        let mut status = SERVICE_STATUS::default();
        unsafe { ControlService(self.handle, SERVICE_CONTROL_STOP, &mut status) }
            .map_err(|e| self.fail(e))?;
        self.wait(SERVICE_STOPPED)
    }

    fn start(&self) -> Outcome {
        if self.state()? != SERVICE_RUNNING {
            unsafe { StartServiceW(self.handle, None) }.map_err(|e| self.fail(e))?;
        }
        self.wait(SERVICE_RUNNING)
    }
}

/* ── The registry ────────────────────────────────────── */

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// Administrators can't create keys among the sound settings, but those who restore backups can.
/// That's for this program alone, and only while it runs.
fn take_privileges() -> Outcome {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)
            .map_err(|e| e.to_string())?;
        let mut result = Ok(());
        for name in [SE_BACKUP_NAME, SE_RESTORE_NAME] {
            let mut luid = LUID::default();
            result = result.and(LookupPrivilegeValueW(w!(""), name, &mut luid));
            let wanted = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
            };
            result = result
                .and_then(|()| AdjustTokenPrivileges(token, false, Some(&wanted), 0, None, None));
        }
        let _ = CloseHandle(token);
        result.map_err(|e| e.to_string())
    }
}

/// Opens a key of the computer, or makes it.
fn open(path: &str) -> Result<Key, String> {
    create(path, REG_OPTION_NON_VOLATILE)
}

fn create(path: &str, kind: REG_OPEN_CREATE_OPTIONS) -> Result<Key, String> {
    let (name, mut key) = (HSTRING::from(path), HKEY::default());
    let mut last = ERROR_SUCCESS;
    for options in [kind, kind | REG_OPTION_BACKUP_RESTORE] {
        last = unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                &name,
                0,
                PCWSTR::null(),
                options,
                KEY_ALL_ACCESS,
                None,
                &mut key,
                None,
            )
        };
        if last == ERROR_SUCCESS {
            return Ok(Key(key));
        }
    }
    Err(format!("{path}: {}", last.to_hresult().message()))
}

fn children(key: &Key) -> Vec<String> {
    let mut names = Vec::new();
    for index in 0.. {
        let (mut buf, mut len) = ([0u16; 256], 256u32);
        let name = windows::core::PWSTR(buf.as_mut_ptr());
        let found = unsafe {
            RegEnumKeyExW(key.0, index, name, &mut len, None, windows::core::PWSTR::null(), None, None)
        };
        if found != ERROR_SUCCESS {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    names
}

fn get(key: &Key, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
    let name = HSTRING::from(name);
    let (mut kind, mut len) = (REG_VALUE_TYPE::default(), 0u32);
    unsafe {
        let found = RegQueryValueExW(key.0, &name, None, Some(&mut kind), None, Some(&mut len));
        if found != ERROR_SUCCESS {
            return None;
        }
        let mut data = vec![0u8; len as usize];
        let at = (len > 0).then_some(data.as_mut_ptr());
        let read = RegQueryValueExW(key.0, &name, None, Some(&mut kind), at, Some(&mut len));
        data.truncate(len as usize);
        (read == ERROR_SUCCESS).then_some((kind, data))
    }
}

fn set(key: &Key, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Outcome {
    let done = unsafe { RegSetValueExW(key.0, &HSTRING::from(name), 0, kind, Some(data)) };
    if done == ERROR_SUCCESS {
        return Ok(());
    }
    Err(format!("{name}: {}", done.to_hresult().message()))
}

fn delete(key: &Key, name: &str) {
    unsafe {
        let _ = RegDeleteValueW(key.0, &HSTRING::from(name));
    }
}

/// Changes a value, keeping what was there the first time. Nothing is kept as nothing.
fn replace(key: &Key, backup: &Key, name: &str, kind: REG_VALUE_TYPE, data: &[u8]) -> Outcome {
    if get(backup, name).is_none() {
        let (kind, data) = get(key, name).unwrap_or((REG_NONE, Vec::new()));
        set(backup, name, kind, &data)?;
    }
    set(key, name, kind, data)
}

fn restore(key: &Key, backup: &Key, name: &str) -> Outcome {
    match get(backup, name) {
        Some((REG_NONE, _)) => {
            delete(key, name);
            Ok(())
        }
        Some((kind, data)) => set(key, name, kind, &data),
        None => Ok(()),
    }
}

/// Whether something of the driver may be there, even if Windows doesn't use it yet.
pub fn has_driver_mark() -> bool {
    number(OWN_KEY, DRIVER_MARK).is_some()
}

/// Whether the computer has to restart for the driver to work.
pub fn needs_restart() -> bool {
    crate::components::hklm_key_exists(RESTART_KEY)
}

fn forget_restart() {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(RESTART_KEY));
    }
}

/// Why the driver couldn't be installed, in Windows' words.
pub fn driver_error() -> String {
    crate::components::read_hklm_sz(OWN_KEY, DRIVER_ERROR).unwrap_or_default()
}

fn number(path: &str, name: &str) -> Option<u32> {
    // Only to look: anyone may, and it doesn't make the key.
    let (mut value, mut len) = (0u32, 4u32);
    let found = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut len),
        )
    };
    (found == ERROR_SUCCESS).then_some(value)
}

/// Texts as the registry keeps them, each with its end.
fn wide(texts: &[&str]) -> Vec<u8> {
    texts
        .iter()
        .flat_map(|text| text.encode_utf16().chain([0]))
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_its_own_driver() {
        let inf = include_bytes!("../../../drivers/windows-kmdf/PodStudioAAP.inf");
        let wide: Vec<u8> = inf.iter().flat_map(|b| [*b, 0]).collect();
        assert!(is_ours(inf) && is_ours(&wide));
        assert!(!is_ours(b"") && !is_ours(b"[Version]\r\nClass = Bluetooth"));
    }

    /// As an administrator, which CI is.
    #[test]
    fn leaves_the_certificates_as_they_were() {
        if unsafe { !IsUserAnAdmin().as_bool() } {
            return;
        }
        for name in STORES {
            Store::open(name).unwrap().clean().unwrap();
        }
        assert!(Store::open("Root").unwrap().add(b"not one").is_err());
    }

    #[test]
    fn knows_its_files_and_finds_windows() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(sha256(b"").unwrap(), empty);
        let parts = "podstudioaap.cat=12;PodStudioAAP.inf=34";
        assert_eq!(hash_in(parts, "PodStudioAAP.cat"), Some("12"));
        assert_eq!(hash_in(parts, "PodStudioAAP.sys"), None);
        assert!(safe_folder().unwrap().ends_with("PodStudio"));
        assert!(SYSTEM32.join("bcdedit.exe").exists());
    }

    #[test]
    fn only_takes_outputs() {
        let guid = "{0f1a2b3c-4d5e-6f70-8192-a3b4c5d6e7f8}";
        assert_eq!(output_guid(&format!("{{0.0.0.00000000}}.{guid}")), Some(guid));
        for wrong in [guid, "", r"{0.0.0.00000000}.{..\..\Run}", "{0.0.1.00000000}.{0f1a2b3c-4d5e-6f70-8192-a3b4c5d6e7f8}"] {
            assert_eq!(output_guid(wrong), None, "{wrong}");
        }
    }

    /// In a key of its own that it deletes. It needs an administrator, which CI is.
    #[test]
    fn puts_the_registry_back() {
        if unsafe { !IsUserAnAdmin().as_bool() } {
            return;
        }
        take_privileges().unwrap();
        let root = format!(r"SOFTWARE\PodStudioTest{}", std::process::id());
        {
            let (key, backup) = (open(&format!(r"{root}\key")).unwrap(), open(&format!(r"{root}\old")).unwrap());
            set(&key, "there", REG_SZ, &wide(&["before"])).unwrap();
            for _ in 0..2 {
                replace(&key, &backup, "there", REG_SZ, &wide(&["ours"])).unwrap();
                replace(&key, &backup, "new", REG_DWORD, &1u32.to_le_bytes()).unwrap();
            }
            assert_eq!(get(&key, "there"), Some((REG_SZ, wide(&["ours"]))));
            restore(&key, &backup, "there").unwrap();
            restore(&key, &backup, "new").unwrap();
            assert_eq!(get(&key, "there"), Some((REG_SZ, wide(&["before"]))));
            assert_eq!(get(&key, "new"), None);
            assert_eq!(children(&open(&root).unwrap()), ["key", "old"]);
        }
        unsafe {
            let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(root));
        }
    }
}
