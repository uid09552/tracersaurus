#!/usr/bin/env python3
"""Stand-in identity provider for the gateway test (ADR 0020).

Runs a real authorization code flow, so the test sees what the gateway does:
it checks the client secret and the PKCE verifier at the token endpoint, signs
ID and access tokens with an RS256 key (through openssl), answers refresh
grants (a refresh token may be used more than once, as with Keycloak's default
and the rotation settings in docs/guides/oidc-auth0.md), and counts what it saw
at /realm/stats. Standard library only.

  stub-idp.py PORT ISSUER KEY_PEM JWKS_JSON CLIENT_ID CLIENT_SECRET AUDIENCE ACCESS_TTL
"""
import base64
import hashlib
import json
import secrets
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlencode, urlparse

PORT, ISSUER, KEY, JWKS, CLIENT_ID, CLIENT_SECRET, AUDIENCE, ACCESS_TTL = sys.argv[1:9]
PORT, ACCESS_TTL = int(PORT), int(ACCESS_TTL)
BASE = urlparse(ISSUER).path  # /realm

lock = threading.Lock()
codes = {}  # code -> authorization request
refresh_tokens = {}  # refresh token -> subject
stats = {
    "authorize": 0,
    "codes_exchanged": 0,
    "bad_client": 0,
    "bad_pkce": 0,
    "refreshes": 0,
    "revocations": 0,
    "logouts": 0,
    "last_authorize": {},
    "last_logout": {},
    "access_tokens": [],
}


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def sign(claims: dict) -> str:
    head = b64url(json.dumps({"alg": "RS256", "typ": "JWT", "kid": "test-key"}).encode())
    body = b64url(json.dumps(claims).encode())
    signature = subprocess.run(
        ["openssl", "dgst", "-sha256", "-sign", KEY],
        input=f"{head}.{body}".encode(),
        capture_output=True,
        check=True,
    ).stdout
    return f"{head}.{body}.{b64url(signature)}"


def tokens(subject: str, nonce: str | None, refresh: str | None = None) -> dict:
    now = int(time.time())
    with lock:
        generation = stats["codes_exchanged"] + stats["refreshes"]
    access = sign({
        "iss": ISSUER, "aud": AUDIENCE, "sub": subject, "iat": now, "exp": now + ACCESS_TTL,
        "tenant": "acme", "roles": ["user"], "gen": generation,
    })
    claims = {"iss": ISSUER, "aud": CLIENT_ID, "sub": subject, "iat": now, "exp": now + 3600}
    if nonce:
        claims["nonce"] = nonce
    refresh = refresh or secrets.token_urlsafe(24)
    with lock:
        refresh_tokens[refresh] = subject
        stats["access_tokens"].append(access)
    return {
        "access_token": access, "token_type": "Bearer", "expires_in": ACCESS_TTL,
        "id_token": sign(claims), "refresh_token": refresh,
    }


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):  # quiet
        pass

    def reply(self, status: int, body=None, headers=None):
        data = json.dumps(body).encode() if body is not None else b""
        self.send_response(status)
        for name, value in (headers or {}).items():
            self.send_header(name, value)
        if body is not None:
            self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        url = urlparse(self.path)
        query = {k: v[0] for k, v in parse_qs(url.query).items()}
        path = url.path[len(BASE):] if url.path.startswith(BASE) else None
        if path == "/.well-known/openid-configuration":
            return self.reply(200, {
                "issuer": ISSUER,
                "authorization_endpoint": f"{ISSUER}/auth",
                "token_endpoint": f"{ISSUER}/token",
                "jwks_uri": f"{ISSUER}/jwks",
                "end_session_endpoint": f"{ISSUER}/logout",
                "revocation_endpoint": f"{ISSUER}/revoke",
                "response_types_supported": ["code"],
                "subject_types_supported": ["public"],
                "id_token_signing_alg_values_supported": ["RS256"],
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post"],
            })
        if path == "/jwks":
            return self.reply(200, json.load(open(JWKS)))
        if path == "/stats":
            with lock:
                return self.reply(200, stats)
        if path == "/auth":
            with lock:
                stats["authorize"] += 1
                stats["last_authorize"] = query
            if (query.get("response_type") != "code" or query.get("client_id") != CLIENT_ID
                    or query.get("code_challenge_method") != "S256" or not query.get("code_challenge")):
                return self.reply(400, {"error": "invalid_request"})
            code = secrets.token_urlsafe(16)
            with lock:
                codes[code] = query
            target = f"{query['redirect_uri']}?{urlencode({'code': code, 'state': query.get('state', '')})}"
            return self.reply(302, headers={"Location": target})
        if path == "/logout":
            with lock:
                stats["logouts"] += 1
                stats["last_logout"] = query
            target = query.get("post_logout_redirect_uri")
            return self.reply(302, headers={"Location": target}) if target else self.reply(200, {})
        return self.reply(404, {"error": "not_found"})

    def client_ok(self, form: dict) -> bool:
        auth = self.headers.get("Authorization", "")
        if auth.startswith("Basic "):
            user, _, password = base64.b64decode(auth[6:]).decode().partition(":")
            return user == CLIENT_ID and password == CLIENT_SECRET
        return form.get("client_id") == CLIENT_ID and form.get("client_secret") == CLIENT_SECRET

    def do_POST(self):
        url = urlparse(self.path)
        length = int(self.headers.get("Content-Length") or 0)
        form = {k: v[0] for k, v in parse_qs(self.rfile.read(length).decode()).items()}
        path = url.path[len(BASE):] if url.path.startswith(BASE) else None
        if path == "/revoke":
            with lock:
                stats["revocations"] += 1
            return self.reply(200, {})
        if path != "/token":
            return self.reply(404, {"error": "not_found"})
        if not self.client_ok(form):
            with lock:
                stats["bad_client"] += 1
            return self.reply(401, {"error": "invalid_client"})
        if form.get("grant_type") == "authorization_code":
            with lock:
                request = codes.pop(form.get("code", ""), None)
            if request is None or form.get("redirect_uri") != request.get("redirect_uri"):
                return self.reply(400, {"error": "invalid_grant"})
            verifier = form.get("code_verifier", "")
            if b64url(hashlib.sha256(verifier.encode()).digest()) != request.get("code_challenge"):
                with lock:
                    stats["bad_pkce"] += 1
                return self.reply(400, {"error": "invalid_grant", "error_description": "PKCE"})
            result = tokens("sub-1", request.get("nonce"))
            with lock:
                stats["codes_exchanged"] += 1
            return self.reply(200, result)
        if form.get("grant_type") == "refresh_token":
            refresh = form.get("refresh_token", "")
            with lock:
                subject = refresh_tokens.get(refresh)
                if subject:
                    stats["refreshes"] += 1
            if not subject:
                return self.reply(400, {"error": "invalid_grant"})
            return self.reply(200, tokens(subject, None, refresh))
        return self.reply(400, {"error": "unsupported_grant_type"})


ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
