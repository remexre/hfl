{
  buildNpmPackage,
  makeWrapper,
  rustPlatform,
  sqlite,
}:

let
  inherit ((fromTOML (builtins.readFile ./api/Cargo.toml)).package) version;

  web = buildNpmPackage {
    pname = "hfl-web";
    inherit version;

    src = ./web;
    npmDepsHash = "sha256-LMSK/BQrwQuFtm8plGcAOyq0uQ48Gy4IzPsMjgc4THc=";

    installPhase = ''
      runHook preInstall
      cp -r dist $out
      runHook postInstall
    '';
  };
in

rustPlatform.buildRustPackage {
  pname = "hfl";
  inherit version;

  src = ./api;
  cargoLock.lockFile = ./api/Cargo.lock;

  nativeBuildInputs = [ makeWrapper ];
  buildInputs = [ sqlite ];
  postInstall = ''
    wrapProgram $out/bin/hfl-api --set-default HFL_WEB_DIR ${web}
  '';

  passthru = { inherit web; };

  meta.mainProgram = "hfl-api";
}
