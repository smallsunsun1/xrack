#!/usr/bin/env python3
"""Run the HTTPS test authorization page for the mobile browser example."""

import argparse
import html
import re
import ssl
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlencode, urlsplit

REDIRECTS = {
    "dev.xrack.oauth-demo://return/sign-in",
    "dev.xrack.oauth-sdk://return/sign-in",
}


class SignInHandler(BaseHTTPRequestHandler):
    def log_request(self, code: int | str = "-", size: int | str = "-") -> None:
        # URLs carry transaction state. Log only the request path.
        self.log_message("%s %s %s", self.command, urlsplit(self.path).path, code)

    def do_GET(self) -> None:
        url = urlsplit(self.path)
        if url.path != "/authorize":
            self.send_error(404)
            return
        fields = parse_qs(url.query)
        redirect = fields.get("redirect_uri", [""])[0]
        state = fields.get("state", [""])[0]
        challenge = fields.get("code_challenge", [""])[0]
        if (
            redirect not in REDIRECTS
            or fields.get("client_id") != ["xrack-demo"]
            or fields.get("response_type") != ["code"]
            or fields.get("code_challenge_method") != ["S256"]
            or not re.fullmatch(r"[A-Za-z0-9_-]{43}", state)
            or not re.fullmatch(r"[A-Za-z0-9_-]{43}", challenge)
            or "code_verifier" in fields
        ):
            self.send_error(400)
            return
        accepted = html.escape(
            f"{redirect}?{urlencode({'code': 'sample-code', 'state': state})}"
        )
        denied = html.escape(
            f"{redirect}?{urlencode({'error': 'access_denied', 'state': state})}"
        )
        page = f"""<!doctype html>
<html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>XRack authorization fixture</title>
<h1>XRack authorization fixture</h1>
<p>Choose the provider response for this test request.</p>
<p><a href="{accepted}">Approve the fixture request</a></p>
<p><a href="{denied}">Decline the fixture request</a></p>
</html>""".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--certificate", type=Path, required=True)
    parser.add_argument("--key", type=Path, required=True)
    parser.add_argument("--port", type=int, default=9443)
    args = parser.parse_args()
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(args.certificate, args.key)
    with ThreadingHTTPServer(("127.0.0.1", args.port), SignInHandler) as server:
        server.socket = context.wrap_socket(server.socket, server_side=True)
        server.serve_forever()


if __name__ == "__main__":
    main()
