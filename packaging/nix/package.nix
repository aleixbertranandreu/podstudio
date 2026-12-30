{
  lib,
  rustPlatform,
  cargo-tauri,
  nodejs,
  importNpmLock,
  pkg-config,
  wrapGAppsHook3,
  webkitgtk_4_1,
  gtk3,
  librsvg,
  libayatana-appindicator,
  fdk_aac,
  pipewire,
  pulseaudio,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "podstudio";
  version = (lib.importTOML ../../Cargo.toml).workspace.package.version;

  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../Cargo.toml
      ../../Cargo.lock
      ../../crates
      ../../apps/desktop
      ../../panels
    ];
  };

  # The app has a workspace of its own.
  cargoRoot = "apps/desktop/src-tauri";
  buildAndTestSubdir = "apps/desktop/src-tauri";
  cargoLock.lockFile = ../../apps/desktop/src-tauri/Cargo.lock;

  npmRoot = "apps/desktop";
  # Each package brings its hash from the lock file, so there's none to update here.
  npmDeps = importNpmLock { npmRoot = ../../apps/desktop; };

  nativeBuildInputs = [
    cargo-tauri.hook
    nodejs
    importNpmLock.npmConfigHook
    pkg-config
    wrapGAppsHook3
  ];

  buildInputs = [
    webkitgtk_4_1
    gtk3
    librsvg
    libayatana-appindicator
  ];

  # The `podstudio` command lives in the other workspace.
  cli = rustPlatform.buildRustPackage {
    pname = "podstudio-cli";
    inherit (finalAttrs) version src;
    cargoLock.lockFile = ../../Cargo.lock;
    cargoBuildFlags = [ "-p" "podstudio-cli" ];
    # They need a sound server and Bluetooth.
    doCheck = false;
  };

  postInstall = ''
    install -Dm755 $cli/bin/podstudio $out/bin/podstudio
    cp -r ${finalAttrs.src}/panels panels-build && chmod -R u+w panels-build
    sh panels-build/build.sh
    cp -r panels-build/dist/share $out
  '';

  # Opened while running: the tray icon, the microphone's decoder and the sound tools.
  preFixup = ''
    gappsWrapperArgs+=(
      --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [ libayatana-appindicator fdk_aac ]}
      --prefix PATH : ${lib.makeBinPath [ pipewire pulseaudio ]}
    )
  '';

  meta = {
    description = "Battery, noise control, ear detection and an equalizer for AirPods and Beats";
    homepage = "https://github.com/aleixbertranandreu/podstudio";
    license = lib.licenses.mit;
    mainProgram = "podstudio-desktop";
    platforms = [ "x86_64-linux" "aarch64-linux" ];
  };
})
