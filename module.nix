{ self }:

{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.hfl;
  inherit (lib) mkOption types;

  db = "/var/lib/hfl/hfl.db";

  # The import/export/stats CLI, run as the service user against the service's database:
  #   hfl-ctl import - < tasks.jsonl
  hfl-ctl = pkgs.writeShellScriptBin "hfl-ctl" ''
    exec sudo -u hfl ${lib.getExe' pkgs.coreutils "env"} HFL_DB=${db} ${lib.getExe cfg.package} "$@"
  '';
in

{
  options.services.hfl = {
    enable = lib.mkEnableOption "hfl, the human-feedback labeling webapp";

    package = mkOption {
      type = types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.hfl;
      defaultText = lib.literalExpression "hfl.packages.\${system}.default";
    };

    port = mkOption {
      type = types.port;
      default = 8473;
      description = "Port to listen on, on localhost only; put a TLS proxy in front.";
    };

    oidc = mkOption {
      type = types.nullOr (
        types.submodule {
          options = {
            issuer = mkOption {
              type = types.str;
              example = "https://auth.example.com";
              description = "The OIDC issuer, e.g. a Pocket ID instance. hfl fetches its discovery document at startup.";
            };
            clientId = mkOption {
              type = types.str;
              description = ''
                A public client (PKCE, no secret) whose callback URL is hfl's own URL, e.g.
                `https://hfl.example.com/`.
              '';
            };
            requireGroup = mkOption {
              type = types.nullOr types.str;
              default = null;
              example = "labelers";
              description = ''
                Only let members of this group log in. Checked at login only, so someone removed from
                the group keeps their session until it expires (30 days).
              '';
            };
          };
        }
      );
      default = null;
      description = ''
        Log users in with OIDC. If null, hfl instead trusts the `Tailscale-User-*` headers, so it
        must only be reachable through `tailscale serve` (see `tailscaleService`).
      '';
    };

    tailscaleService = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "hfl";
      description = ''
        If set, serve hfl over HTTPS as the Tailscale Service `svc:<name>`. Unless `oidc` is set,
        users are identified by the `Tailscale-User-*` headers that `tailscale serve` adds. The host
        must be tagged and the service defined in the admin console.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ hfl-ctl ];

    services.tailscale.serve = lib.mkIf (cfg.tailscaleService != null) {
      enable = true;
      services.${cfg.tailscaleService}.endpoints."tcp:443" = "http://127.0.0.1:${toString cfg.port}";
    };

    systemd.services.hfl = {
      description = "hfl human-feedback labeling";
      wantedBy = [ "multi-user.target" ];
      # OIDC discovery happens at startup.
      wants = [ "network-online.target" ];
      after = [ "network-online.target" ];

      environment = {
        HFL_BIND = "127.0.0.1:${toString cfg.port}";
        HFL_DB = db;
      }
      // (
        if cfg.oidc != null then
          {
            HFL_ISSUER = cfg.oidc.issuer;
            HFL_CLIENT_ID = cfg.oidc.clientId;
          }
          // lib.optionalAttrs (cfg.oidc.requireGroup != null) {
            HFL_REQUIRE_GROUP = cfg.oidc.requireGroup;
          }
        else
          {
            HFL_NAME_HEADER = "Tailscale-User-Name";
            HFL_USER_HEADER = "Tailscale-User-Login";
          }
      );

      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} serve";
        Restart = "on-failure";
        # e.g. the issuer isn't up yet at boot
        RestartSec = 5;
        User = "hfl";
        Group = "hfl";
        StateDirectory = "hfl";

        CapabilityBoundingSet = "";
        LockPersonality = true;
        MemoryDenyWriteExecute = true;
        NoNewPrivileges = true;
        PrivateDevices = true;
        PrivateTmp = true;
        ProtectClock = true;
        ProtectControlGroups = true;
        ProtectHome = true;
        ProtectHostname = true;
        ProtectKernelLogs = true;
        ProtectKernelModules = true;
        ProtectKernelTunables = true;
        ProtectSystem = "strict";
        RestrictAddressFamilies = [
          "AF_INET"
          "AF_INET6"
          "AF_UNIX" # nscd, for resolving the issuer
        ];
        RestrictNamespaces = true;
        RestrictRealtime = true;
        SystemCallArchitectures = "native";
        SystemCallFilter = [ "@system-service" ];
      };
    };

    users = {
      groups.hfl = { };
      users.hfl = {
        isSystemUser = true;
        group = "hfl";
        home = "/var/lib/hfl";
      };
    };
  };
}
