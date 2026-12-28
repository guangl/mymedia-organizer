"""Validate the public guide against the release manifest before deployment."""
import re
import tomllib
from html.parser import HTMLParser
from pathlib import Path


class Guide(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids = set()
        self.links = []
        self.text = []

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key == "id":
                assert value not in self.ids, value
                self.ids.add(value)
            if key in ("href", "src"):
                self.links.append(value)

    def handle_data(self, data):
        self.text.append(data)


manifest = tomllib.loads(Path("Cargo.toml").read_text())
package = manifest["package"]
version = manifest["workspace"].get("package", package)["version"]
guide = Guide()
guide.feed(Path("docs/index.html").read_text())
guide.close()
text = "".join(guide.text)
assert {"start", "install", "api", "errors", "release"} <= guide.ids
assert f"ghcr.io/guangl/{package['name']}:v{version}" in text
for link in guide.links:
    if link.startswith("#"):
        assert link[1:] in guide.ids, link
    elif not link.startswith("https://"):
        assert link in ("style.css", "site.js", "rpc.proto"), link
        assert Path("src" if link == "rpc.proto" else "docs", link).is_file()
schema = Path("src/rpc.proto").read_text()
assert "rpc.proto" in guide.links
assert "MYMEDIA_ORGANIZER_URL" in text and "Connect-Protocol-Version: 1" in text
assert "http://127.0.0.1:8792/mymedia.organizer.v1.OrganizerService/Plan" in text
for method in re.findall(r"\brpc (\w+)\(", schema):
    assert method in text, method
