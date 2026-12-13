{ self, pkgs }:

pkgs.testers.runNixOSTest {
  name = "hfl";

  nodes = {
    # Trusting tailscale serve's identity headers.
    header = {
      imports = [ self.nixosModules.default ];
      services.hfl.enable = true;
    };

    # Logging in through a fake OIDC issuer, members of `labelers` only.
    oidc = {
      imports = [ self.nixosModules.default ];
      services.hfl = {
        enable = true;
        oidc = {
          issuer = "http://127.0.0.1:9000";
          clientId = "hfl";
          requireGroup = "labelers";
        };
      };
      systemd.services.mock-oidc = {
        wantedBy = [ "multi-user.target" ];
        before = [ "hfl.service" ];
        serviceConfig.ExecStart = "${pkgs.python3.interpreter} ${./mock-oidc.py} 9000";
      };
    };
  };

  testScript = ''
    import json

    start_all()

    with subtest("header auth"):
        header.wait_for_unit("hfl.service")
        header.wait_for_open_port(8473)
        header.succeed("hfl-ctl import - < ${../sample/tasks.jsonl}")
        header.fail("curl -sf localhost:8473/api/me")
        me = json.loads(header.succeed(
            "curl -sf localhost:8473/api/me"
            " -H 'Tailscale-User-Login: amy@example.com'"
            " -H 'Tailscale-User-Name: =?utf-8?q?Ren=C3=A9e?='"
        ))
        assert me["name"] == "Renée", me
        task = json.loads(header.succeed(
            "curl -sf localhost:8473/api/tasks/next -H 'Tailscale-User-Login: amy@example.com'"
        ))
        assert task["task"]["kind"], task
        header.succeed("hfl-ctl stats")
        header.succeed("curl -sf localhost:8473/ | grep -q manifest.webmanifest")

    with subtest("oidc auth"):
        oidc.wait_for_unit("hfl.service")
        oidc.wait_for_open_port(8473)
        config = json.loads(oidc.succeed("curl -sf localhost:8473/api/config"))
        assert "groups" in config["scope"].split(), config

        def login(groups):
            redirect = oidc.succeed(
                "curl -s -o /dev/null -w '%{redirect_url}' 'http://127.0.0.1:9000/authorize"
                f"?client_id=hfl&redirect_uri=http://hfl/&state=s&scope=openid+profile+groups&groups={groups}'"
            )
            code = redirect.split("code=")[1].split("&")[0]
            body = json.dumps({"code": code, "code_verifier": "v", "redirect_uri": "http://hfl/"})
            out = oidc.succeed(
                "curl -s -w '\\n%{http_code}' -H 'Content-Type: application/json'"
                f" -d '{body}' localhost:8473/api/auth/login"
            )
            resp, status = out.rsplit("\n", 1)
            return int(status), json.loads(resp)

        status, resp = login("staff,labelers")
        assert status == 200, resp
        me = json.loads(oidc.succeed(
            f"curl -sf localhost:8473/api/me -H 'Authorization: Bearer {resp['token']}'"
        ))
        assert me["name"] == "amy", me

        status, resp = login("staff")
        assert status == 403, resp
        status, resp = login("")
        assert status == 403, resp
  '';
}
