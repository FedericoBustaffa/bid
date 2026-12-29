"""Throwaway test: how good does ink feel in the tablet's browser?

Serves one page to devices on the same network, behind a secret link, until Ctrl+C or 30 minutes.
Run: python3 serve.py          (or `--local` for this computer only)
"""
import base64, http.server, ipaddress, json, pathlib, secrets, socket, ssl, subprocess, sys, tempfile, threading

HERE = pathlib.Path(__file__).parent
PAGES = HERE / "pages"
PORT, MINUTES, LARGEST = 8443, 30, 10_000_000
LOCAL = "--local" in sys.argv


def own_address():
    if LOCAL:
        return "127.0.0.1"
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.connect(("192.0.2.1", 9))  # sends nothing: it only picks the network in use
        address = s.getsockname()[0]
    if not ipaddress.ip_address(address).is_private:
        sys.exit(f"{address} is a public address, so this would be visible from outside. Not started.")
    return address


ADDRESS = own_address()
SECRET = "/" + secrets.token_urlsafe(9)


class Handler(http.server.BaseHTTPRequestHandler):
    timeout = 20

    def answer(self, code, kind="text/plain", body=b""):
        self.send_response(code)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(body)))
        self.send_header("cache-control", "no-store")
        self.send_header("referrer-policy", "no-referrer")
        self.end_headers()
        self.wfile.write(body)

    def known(self):
        return secrets.compare_digest(self.path.encode(), SECRET.encode())

    def do_GET(self):
        if self.known():
            self.answer(200, "text/html; charset=utf-8", (HERE / "ink.html").read_bytes())
        else:
            self.answer(404)

    def do_POST(self):
        size = int(self.headers.get("content-length") or 0)
        if not self.known() or not 0 < size <= LARGEST:
            return self.answer(404)
        try:
            sent = json.loads(self.rfile.read(size))
            picture = base64.b64decode(sent["png"].split(",", 1)[1], validate=True)
            assert picture.startswith(b"\x89PNG")
            measures = json.dumps(sent["measures"], indent=1)
        except Exception:
            return self.answer(400)
        PAGES.mkdir(exist_ok=True)
        name = f"page-{len(list(PAGES.glob('*.png'))) + 1}"
        (PAGES / f"{name}.png").write_bytes(picture)
        (PAGES / f"{name}.json").write_text(measures)
        print(f"\nReceived {PAGES / name}.png\n{measures}", flush=True)
        self.answer(200, body=name.encode())

    def log_message(self, *_):
        pass


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def handle_error(self, *_):
        pass  # devices drop the connection while the certificate warning is shown


server = Server((ADDRESS, PORT), Handler)
if not LOCAL:
    with tempfile.TemporaryDirectory() as d:
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2",
                        "-subj", "/CN=Break It Down ink test", "-addext", f"subjectAltName=IP:{ADDRESS}",
                        "-keyout", f"{d}/key", "-out", f"{d}/cert"], check=True, capture_output=True)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(f"{d}/cert", f"{d}/key")
    # The handshake happens in each connection's own thread, so a stuck one doesn't block the others.
    server.socket = tls.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
link = f"{'http' if LOCAL else 'https'}://{ADDRESS}:{PORT}{SECRET}"
if not LOCAL:
    subprocess.run(["qrencode", "-t", "ANSIUTF8", link])
print(f"{link}\nStops with Ctrl+C, or by itself after {MINUTES} minutes.", flush=True)
stop = threading.Timer(MINUTES * 60, server.shutdown)
stop.daemon = True
stop.start()
try:
    server.serve_forever()
except KeyboardInterrupt:
    pass
print("Stopped.")
