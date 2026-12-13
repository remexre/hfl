# A fake OIDC issuer for the VM test. /authorize redirects straight back with a code, and the
# userinfo's `groups` claim is whatever was passed as `groups` to /authorize (comma-separated).
import json
import secrets
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlencode, urlparse

PORT = int(sys.argv[1])
ISSUER = f"http://127.0.0.1:{PORT}"
codes, tokens = {}, {}


class Handler(BaseHTTPRequestHandler):
    def reply(self, status, body=None, location=None):
        self.send_response(status)
        if location:
            self.send_header("Location", location)
        data = json.dumps(body).encode() if body is not None else b""
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        url = urlparse(self.path)
        q = {k: v[0] for k, v in parse_qs(url.query).items()}
        if url.path == "/.well-known/openid-configuration":
            return self.reply(200, {
                "issuer": ISSUER,
                "authorization_endpoint": ISSUER + "/authorize",
                "token_endpoint": ISSUER + "/token",
                "userinfo_endpoint": ISSUER + "/userinfo",
            })
        if url.path == "/authorize":
            code = secrets.token_hex(8)
            codes[code] = {
                "redirect_uri": q["redirect_uri"],
                "scope": q.get("scope", "").split(),
                "groups": [g for g in q.get("groups", "").split(",") if g],
            }
            params = urlencode({"code": code, "state": q.get("state", "")})
            return self.reply(302, location=f"{q['redirect_uri']}?{params}")
        if url.path == "/userinfo":
            grant = tokens.get(self.headers.get("Authorization", "").removeprefix("Bearer "))
            if not grant:
                return self.reply(401, {"error": "invalid_token"})
            info = {"sub": "user-1", "preferred_username": "amy"}
            if "groups" in grant["scope"]:
                info["groups"] = grant["groups"]
            return self.reply(200, info)
        self.reply(404, {})

    def do_POST(self):
        form = parse_qs(self.rfile.read(int(self.headers.get("Content-Length", 0))).decode())
        grant = codes.pop(form.get("code", [""])[0], None)
        if self.path != "/token" or not grant or form.get("redirect_uri", [""])[0] != grant["redirect_uri"]:
            return self.reply(400, {"error": "invalid_grant"})
        token = secrets.token_hex(8)
        tokens[token] = grant
        self.reply(200, {"access_token": token, "token_type": "Bearer"})


HTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
