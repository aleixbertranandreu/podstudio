//! `podstudio setup`: adds and removes the two optional parts that go inside Windows, as
//! administrator and in a terminal of its own, where it can explain things and ask.
//!
//! - The driver, which noise control and the headphones' settings need.
//! - The sound component, for Spatial Audio and the equalizer.
//!
//! What was there before is kept in the registry, where only administrators can write, and put
//! back when they're removed.

use crate::components::{APO_MODE_EFFECT, PODSTUDIO_APO_CLSID};
use podstudio_core::Lang;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_BACKUP_NAME,
    SE_PRIVILEGE_ENABLED, SE_RESTORE_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, REG_DWORD, REG_MULTI_SZ, REG_NONE,
    REG_OPTION_BACKUP_RESTORE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::IsUserAnAdmin;

const OWN_KEY: &str = r"SOFTWARE\PodStudio";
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

/// Runs what comes after `podstudio setup`.
pub fn run(args: &[String]) -> bool {
    let lang = Lang::system();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = if unsafe { !IsUserAnAdmin().as_bool() } {
        Err(say(
            lang,
            "This needs to run as administrator.",
            "Esto necesita permisos de administrador.",
            "Això necessita permisos d'administrador.",
        ))
    } else {
        match args[..] {
            ["driver"] => install_driver(lang),
            ["driver", "remove"] => remove_driver(lang),
            ["sound", "remove"] => remove_sound(lang),
            ["sound", endpoint] => install_sound(lang, endpoint),
            _ => Err("podstudio setup <driver | sound <output>> [remove]".into()),
        }
    };
    if let Err(why) = &done {
        println!("\n{why}");
    }
    println!();
    ask(&say(
        lang,
        "Press Enter to close.",
        "Pulsa Intro para cerrar.",
        "Prem Retorn per tancar.",
    ));
    done.is_ok()
}

fn say(lang: Lang, en: &str, es: &str, ca: &str) -> String {
    match lang {
        Lang::En => en,
        Lang::Es => es,
        Lang::Ca => ca,
    }
    .into()
}

fn ask(text: &str) -> String {
    print!("{text} ");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    let _ = io::stdin().lock().read_line(&mut answer);
    answer.trim().to_lowercase()
}

/// Only a clear yes counts.
fn agrees(lang: Lang, en: &str, es: &str, ca: &str) -> bool {
    let question = say(lang, en, es, ca);
    let hint = say(lang, "[y/N]", "[s/N]", "[s/N]");
    let answer = ask(&format!("\n{question} {hint}"));
    matches!(answer.as_str(), "y" | "yes" | "s" | "si" | "sí")
}

fn nothing_done(lang: Lang) -> String {
    say(lang, "Nothing was changed.", "No se ha cambiado nada.", "No s'ha canviat res.")
}

/// One of Windows' own programs, by its full path: nothing else with that name.
fn system(program: &str) -> Command {
    let root = std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into());
    Command::new(Path::new(&root).join("System32").join(program))
}

fn check(what: &str, status: io::Result<ExitStatus>, fine: &[i32]) -> Outcome {
    match status {
        Ok(s) if s.code().is_some_and(|c| fine.contains(&c)) => Ok(()),
        Ok(s) => Err(format!("{what}: {s}")),
        Err(err) => Err(format!("{what}: {err}")),
    }
}

/// A file that came with the app.
fn part(path: &str) -> Result<PathBuf, String> {
    let file = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(path);
    file.exists().then_some(file.clone()).ok_or(format!("{}: ?", file.display()))
}

/* ── The driver ──────────────────────────────────────── */

fn install_driver(lang: Lang) -> Outcome {
    let inf = part(r"driver\PodStudioAAP.inf")?;
    let certificate = part(r"driver\PodStudioTest.cer")?;
    println!("{}", say(
        lang,
        "PodStudio driver (experimental)\n\n\
         It lets PodStudio change the noise control and the settings of your headphones.\n\
         It runs inside Windows: if it fails, the computer can stop with a blue screen.\n\
         It isn't signed by Microsoft, so Windows only loads it in test mode, which:\n\
         \x20 - accepts any other driver signed this way too, so it's less safe\n\
         \x20 - shows \"Test Mode\" in a corner of the desktop\n\
         \x20 - stops some games with anti-cheat from starting\n\n\
         If the disk is encrypted with BitLocker, have its recovery key at hand:\n\
         https://aka.ms/myrecoverykey",
        "Controlador de PodStudio (experimental)\n\n\
         Permite que PodStudio cambie el control de ruido y los ajustes de tus auriculares.\n\
         Funciona dentro de Windows: si falla, el ordenador puede pararse con un pantallazo azul.\n\
         No lo firma Microsoft, así que Windows solo lo carga en modo de prueba, que:\n\
         \x20 - acepta también cualquier otro controlador firmado así, y por eso es menos seguro\n\
         \x20 - muestra \"Modo de prueba\" en una esquina del escritorio\n\
         \x20 - impide abrir algunos juegos con sistema antitrampas\n\n\
         Si el disco está cifrado con BitLocker, ten a mano su clave de recuperación:\n\
         https://aka.ms/myrecoverykey",
        "Controlador de PodStudio (experimental)\n\n\
         Permet que PodStudio canviï el control de soroll i els ajustos dels teus auriculars.\n\
         Funciona dins de Windows: si falla, l'ordinador es pot aturar amb una pantalla blava.\n\
         No el signa Microsoft, així que Windows només el carrega en mode de prova, que:\n\
         \x20 - accepta també qualsevol altre controlador signat així, i per això és menys segur\n\
         \x20 - mostra \"Mode de prova\" en un racó de l'escriptori\n\
         \x20 - impedeix obrir alguns jocs amb sistema antitrampes\n\n\
         Si el disc està xifrat amb BitLocker, tingues a mà la clau de recuperació:\n\
         https://aka.ms/myrecoverykey",
    ));
    if number(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled")
        == Some(1)
    {
        return Err(format!("{}\n{}", say(
            lang,
            "Secure Boot is on, and with it Windows never loads this driver. It's turned off in\n\
             the computer's firmware settings (BIOS). Without it, PodStudio still shows the\n\
             battery, connects and controls the sound.",
            "El arranque seguro está activado, y con él Windows nunca carga este controlador. Se\n\
             desactiva en los ajustes del firmware del ordenador (BIOS). Sin él, PodStudio sigue\n\
             mostrando la batería, conectando y controlando el sonido.",
            "L'arrencada segura està activada, i amb ella Windows mai carrega aquest controlador.\n\
             Es desactiva als ajustos del firmware de l'ordinador (BIOS). Sense ell, PodStudio\n\
             continua mostrant la bateria, connectant i controlant el so.",
        ), nothing_done(lang)));
    }
    let question = (
        "Install it?",
        "¿Quieres instalarlo?",
        "El vols instal·lar?",
    );
    if !agrees(lang, question.0, question.1, question.2) {
        return Err(nothing_done(lang));
    }

    println!("\n{}", say(
        lang,
        "Making a restore point…",
        "Creando un punto de restauración…",
        "Creant un punt de restauració…",
    ));
    let made = system(r"WindowsPowerShell\v1.0\powershell.exe")
        .args(["-NoProfile", "-Command"])
        .arg("Checkpoint-Computer -Description PodStudio -RestorePointType DEVICE_DRIVER_INSTALL -ErrorAction Stop")
        .status();
    if check("Checkpoint-Computer", made, &[0]).is_err()
        && !agrees(
            lang,
            "Windows couldn't make one. Go on without it?",
            "Windows no ha podido crearlo. ¿Seguir sin él?",
            "Windows no l'ha pogut crear. Vols continuar sense?",
        )
    {
        return Err(nothing_done(lang));
    }

    let restart = !crate::components::is_test_signing_enabled();
    if restart {
        check("bcdedit", system("bcdedit.exe").args(["/set", "testsigning", "on"]).status(), &[0])?;
        set(&open(OWN_KEY)?, "TestSigning", REG_DWORD, &1u32.to_le_bytes())?;
    }
    for store in ["Root", "TrustedPublisher"] {
        let added = system("certutil.exe").args(["-f", "-addstore", store]).arg(&certificate).status();
        check("certutil", added, &[0])?;
    }
    // It may also ask for a restart, or find no headphones to use it with yet.
    let added = system("pnputil.exe").arg("/add-driver").arg(&inf).arg("/install").status();
    check("pnputil", added, &[0, 3010, 259])?;
    println!("\n{}", if restart {
        say(
            lang,
            "Done. Restart the computer, and connect your headphones.",
            "Listo. Reinicia el ordenador y conecta los auriculares.",
            "Fet. Reinicia l'ordinador i connecta els auriculars.",
        )
    } else {
        say(
            lang,
            "Done. Disconnect your headphones and connect them again.",
            "Listo. Desconecta los auriculares y vuelve a conectarlos.",
            "Fet. Desconnecta els auriculars i torna'ls a connectar.",
        )
    });
    Ok(())
}

fn remove_driver(lang: Lang) -> Outcome {
    let listed = system("pnputil.exe").arg("/enum-drivers").output().map_err(|e| e.to_string())?;
    for name in published_names(&String::from_utf8_lossy(&listed.stdout)) {
        let gone = system("pnputil.exe")
            .args(["/delete-driver", &name, "/uninstall", "/force"])
            .status();
        check("pnputil", gone, &[0, 3010])?;
    }
    for store in ["Root", "TrustedPublisher"] {
        // Each version may have left its own.
        for _ in 0..10 {
            let gone = system("certutil.exe").args(["-delstore", store, CERTIFICATE]).output();
            if !gone.is_ok_and(|out| out.status.success()) {
                break;
            }
        }
    }
    println!("{}", say(
        lang,
        "The driver is gone.",
        "El controlador ya no está.",
        "El controlador ja no hi és.",
    ));
    let own = open(OWN_KEY)?;
    if get(&own, "TestSigning").is_some()
        && agrees(
            lang,
            "PodStudio turned on Windows' test mode. Turn it off?",
            "PodStudio activó el modo de prueba de Windows. ¿Quieres desactivarlo?",
            "PodStudio va activar el mode de prova de Windows. El vols desactivar?",
        )
    {
        let off = system("bcdedit.exe").args(["/set", "testsigning", "off"]).status();
        check("bcdedit", off, &[0])?;
        delete(&own, "TestSigning");
        println!("{}", say(
            lang,
            "It will be off after a restart. Then you can turn Secure Boot on again.",
            "Quedará desactivado al reiniciar. Después ya puedes volver a activar el arranque seguro.",
            "Quedarà desactivat en reiniciar. Després ja pots tornar a activar l'arrencada segura.",
        ));
    }
    Ok(())
}

/// Windows' names for this driver, such as `oem12.inf`, from a list in the user's language.
fn published_names(list: &str) -> Vec<String> {
    let list = list.replace('\r', "").to_ascii_lowercase();
    list.split("\n\n")
        .filter(|block| block.contains("podstudioaap.inf"))
        .filter_map(|block| block.split_whitespace().find(|w| w.starts_with("oem") && w.ends_with(".inf")))
        .map(str::to_string)
        .collect()
}

/* ── The sound component ─────────────────────────────── */

fn dll_folder() -> PathBuf {
    let programs = std::env::var_os("ProgramFiles").unwrap_or(r"C:\Program Files".into());
    Path::new(&programs).join("PodStudio")
}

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

fn install_sound(lang: Lang, endpoint: &str) -> Outcome {
    let source = part(r"apo\PodStudioAPO.dll")?;
    let guid = output_guid(endpoint).ok_or(format!("{endpoint}: ?"))?;
    println!("{}", say(
        lang,
        "Spatial Audio and equalizer (experimental)\n\n\
         They work inside Windows' sound engine, and only on your headphones.\n\
         It isn't signed by Microsoft, so Windows has to be told to accept components like it,\n\
         from any app. Some apps with protected music or films may then refuse to play.\n\
         The sound stops for a few seconds now. Everything is put back when it's removed.",
        "Audio espacial y ecualizador (experimental)\n\n\
         Funcionan dentro del motor de sonido de Windows, y solo en tus auriculares.\n\
         No lo firma Microsoft, así que hay que decirle a Windows que acepte componentes como\n\
         este, de cualquier aplicación. Algunas con música o películas protegidas quizá dejen\n\
         de reproducirlas.\n\
         El sonido se para ahora unos segundos. Al quitarlo, todo vuelve a como estaba.",
        "Àudio espacial i equalitzador (experimental)\n\n\
         Funcionen dins del motor de so de Windows, i només als teus auriculars.\n\
         No el signa Microsoft, així que cal dir a Windows que accepti components com aquest,\n\
         de qualsevol aplicació. Algunes amb música o pel·lícules protegides potser deixin de\n\
         reproduir-les.\n\
         El so s'atura ara uns segons. En treure'l, tot torna a com estava.",
    ));
    let question = (
        "Install it?",
        "¿Quieres instalarlo?",
        "El vols instal·lar?",
    );
    if !agrees(lang, question.0, question.1, question.2) {
        return Err(nothing_done(lang));
    }
    take_privileges()?;
    let result = with_sound_stopped(|| {
        // Where only administrators can change it: a system service is going to load it.
        let folder = dll_folder();
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let dll = folder.join("PodStudioAPO.dll");
        copy_when_free(&source, &dll)?;
        check("regsvr32", system("regsvr32.exe").arg("/s").arg(&dll).status(), &[0])?;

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
        return Err(format!("{why}\n{}", nothing_done(lang)));
    }
    println!("\n{}", say(
        lang,
        "Done. Choose the sound in PodStudio. If something sounds wrong, remove it there.",
        "Listo. Elige el sonido en PodStudio. Si algo suena mal, quítalo desde ahí.",
        "Fet. Tria el so a PodStudio. Si alguna cosa sona malament, treu-lo des d'allà.",
    ));
    Ok(())
}

fn remove_sound(lang: Lang) -> Outcome {
    take_privileges()?;
    with_sound_stopped(put_back)?;
    println!("{}", say(
        lang,
        "Gone. Windows' sound is as it was.",
        "Ya no está. El sonido de Windows vuelve a ser el de antes.",
        "Ja no hi és. El so de Windows torna a ser el d'abans.",
    ));
    Ok(())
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
    let dll = dll_folder().join("PodStudioAPO.dll");
    if dll.exists() {
        let _ = system("regsvr32.exe").args(["/u", "/s"]).arg(&dll).status();
        let _ = std::fs::remove_file(&dll);
        // Only if nothing else is there.
        let _ = std::fs::remove_dir(dll_folder());
    }
    Ok(())
}

/// The sound engine reads all this when it starts, and has the component open meanwhile.
fn with_sound_stopped(change: impl FnOnce() -> Outcome) -> Outcome {
    let _ = system("net.exe").args(["stop", "Audiosrv", "/y"]).status();
    let done = change();
    let started = check("Audiosrv", system("net.exe").args(["start", "Audiosrv"]).status(), &[0]);
    done.and(started)
}

fn copy_when_free(from: &Path, to: &Path) -> Outcome {
    let mut last = String::new();
    for _ in 0..20 {
        match std::fs::copy(from, to) {
            Ok(_) => return Ok(()),
            Err(err) => last = format!("{}: {err}", to.display()),
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err(last)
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
    let (name, mut key) = (HSTRING::from(path), HKEY::default());
    let mut last = ERROR_SUCCESS;
    for options in [Default::default(), REG_OPTION_BACKUP_RESTORE] {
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

fn number(path: &str, name: &str) -> Option<u32> {
    let (_, data) = get(&open(path).ok()?, name)?;
    Some(u32::from_le_bytes(data.try_into().ok()?))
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
    fn finds_its_driver_in_any_language() {
        let list = "Utilidad PnP\r\n\r\nNombre publicado:  oem7.inf\r\nNombre original:  otro.inf\r\n\r\n\
                    Nombre publicado:  oem12.inf\r\nNombre original:  PodStudioAAP.inf\r\nClase: Bluetooth\r\n\r\n";
        assert_eq!(published_names(list), ["oem12.inf"]);
        assert!(published_names("").is_empty());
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
