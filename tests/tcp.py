"""Check the shipped ConnectRPC server over a real loopback connection."""
import json
import signal
import subprocess
import sys
from urllib.error import HTTPError
from urllib.request import Request, urlopen

BINARY = sys.argv[1]
SERVICE = "/mymedia.organizer.v1.OrganizerService/"


def api():
    plan = {"template": "{title}", "fields": {"title": "Film"}}
    stdin = json.dumps({"action": "plan", **plan})
    expected = json.loads(subprocess.check_output([BINARY], input=stdin, text=True, timeout=15))
    proc = subprocess.Popen([BINARY, "serve", "127.0.0.1:0"], stderr=subprocess.PIPE, text=True)
    try:
        address = proc.stderr.readline().strip()
        assert address.startswith("http://127.0.0.1:"), address

        def send(method, payload):
            binary = isinstance(payload, bytes)
            mime = "application/proto" if binary else "application/json"
            request = Request(address + SERVICE + method,
                              payload if binary else json.dumps(payload).encode(),
                              {"Content-Type": mime, "Connect-Protocol-Version": "1"})
            with urlopen(request, timeout=8) as response:
                assert response.headers.get_content_type() == mime
                return response.read() if binary else json.load(response)

        assert send("Plan", plan) == expected
        try:
            send("Plan", {"template": "{title}"})
        except HTTPError as error:
            assert error.code == 400 and json.load(error)["code"] == "invalid_argument"
        else:
            raise AssertionError("invalid request accepted")
        assert send("Plan", plan) == expected
        print("connect-cli-parity-and-recovery")

        # Binary requests use stable Protobuf field numbers and two entries per batch.
        release = b"\x0a\x15\x1a\x04Film\x42\x0d{flat}{title}"
        assert send("Destinations", release * 2) == b"\x0a\x04Film" * 2
        assert send("Compare", b"\x0a\x00" * 2) == b"\x0a\x00" * 2
        print("connect-protobuf-batches")
    finally:
        if proc.poll() is None:
            proc.send_signal(signal.SIGINT)
            assert proc.wait(timeout=10) == 0
    print("graceful-stop")


if not __debug__:
    raise RuntimeError("assertions required")
api()
