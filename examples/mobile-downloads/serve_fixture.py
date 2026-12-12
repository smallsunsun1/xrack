#!/usr/bin/env python3
"""Serve a small offline download with observable progress and a predictable failure."""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import time

SIZE: int = 2 * 1024 * 1024
HEADER: bytes = b"XRack offline sample\n"
PAYLOAD: bytes = HEADER + b"." * (SIZE - len(HEADER))


class Handler(BaseHTTPRequestHandler):
    def do_GET(self) -> None:
        if self.path == "/generate_204":
            self.send_response(204)
            self.end_headers()
            return
        if self.path not in ("/file", "/slow"):
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(SIZE))
        self.end_headers()
        delay: float = 0.10 if self.path == "/file" else 0.24
        try:
            for offset in range(0, SIZE, 16384):
                self.wfile.write(PAYLOAD[offset : offset + 16384])
                self.wfile.flush()
                time.sleep(delay)
        except (BrokenPipeError, ConnectionResetError):
            return


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8844)
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", args.port), Handler) as server:
        server.serve_forever()


if __name__ == "__main__":
    main()
