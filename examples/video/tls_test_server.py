"""Serve a playable HLS fixture with a caller-supplied local certificate."""

import argparse
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import socket
import ssl


class FixtureHandler(SimpleHTTPRequestHandler):
    def do_GET(self) -> None:
        if self.path == "/untrusted.m3u8":
            self.path = "/vod.m3u8"
        super().do_GET()


class FixtureServer(ThreadingHTTPServer):
    def __init__(self, context: ssl.SSLContext, directory: Path) -> None:
        self.context: ssl.SSLContext = context
        super().__init__(
            ("127.0.0.1", 9447), partial(FixtureHandler, directory=directory)
        )

    def get_request(self) -> tuple[socket.socket, tuple[str, int]]:
        client, address = super().get_request()
        try:
            client.settimeout(8)
            return self.context.wrap_socket(client, server_side=True), address
        except OSError as error:
            print(f"TLS handshake ended: {error}", flush=True)
            client.close()
            raise


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cert", type=Path, required=True)
    parser.add_argument("--key", type=Path, required=True)
    args = parser.parse_args()
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(args.cert, args.key)
    directory = Path(__file__).resolve().parents[2] / "crates/xrack-media/tests/hls"
    with FixtureServer(context, directory) as server:
        print("HTTPS fixture at https://127.0.0.1:9447/untrusted.m3u8", flush=True)
        server.serve_forever()


if __name__ == "__main__":
    main()
