"""Exercise the shipped executable over stdin, local files and CLI errors."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

BINARY = sys.argv[1]
APP = "organizer"
completed = set()


def passed(name):
    if name in completed:
        raise ValueError(name)
    completed.add(name)


def run(*args, data=None, reject=False, env=None):
    result = subprocess.run([BINARY, *args], input=json.dumps(data), capture_output=True,
                            text=True, timeout=15, env=env)
    if reject:
        assert result.returncode == 1 and "Error:" in result.stderr, result
        return result.stderr
    assert result.returncode == 0, result
    return json.loads(result.stdout)


def json_contract(good, bad):
    expected = run(data=good)
    passed("stdin-json")
    run(data={}, reject=True)
    passed("invalid-request")
    run(data=bad, reject=True)
    passed("invalid-payload")
    run("serve", "127.0.0.1:invalid", reject=True)
    passed("invalid-bind")
    return expected


def exercise(root):
    plan = {"action": "plan", "template": "{title}/{title} ({year})",
            "fields": {"title": "Film", "year": "2026"}}
    assert json_contract(plan, dict(plan, fields={"title": "../unsafe"}))["path"] == "Film/Film (2026)"
    passed("render-template")
    run(data=dict(plan, fields={}), reject=True)
    run(data=dict(plan, fields={"title": "ok", "year": "../unsafe"}), reject=True)
    passed("reject-unsafe-fields")
    group = {"action": "assess", "files": [], "kind": "related"}
    run(data=dict(group, files=[42]), reject=True)
    passed("reject-invalid-group")
    group["files"] = [{"id": i, "problem": "", "info": {"width": w, "height": 720, "duration": 10}}
                      for i, w in enumerate([800, 1280])]
    assert run(data=group)["recommendation"] == {"id": 1, "reason": "resolution"}
    passed("compare-versions")
    source = root / "sample.mkv"
    target = root / "Film.mkv"
    source.write_bytes(b"sample")
    assert run("preview", source, target.name) == {"linked": False, "target": str(target)}
    assert not target.exists()
    passed("preview-no-write")
    assert run("link", source, target.name)["linked"] and source.samefile(target)
    passed("create-hard-link")
    other = root / "existing"
    other.write_bytes(b"preserve")
    run("link", source, other.name, reject=True)
    assert other.read_bytes() == b"preserve" and source.read_bytes() == b"sample"
    passed("no-clobber")
    alias = root / "alias"
    alias.symlink_to(source)
    run("link", alias, "bad", reject=True)
    run("link", source, "../bad", reject=True)
    run("delete", source, "bad", reject=True)
    run("preview", reject=True)
    assert source.exists() and not (root / "bad").exists()
    passed("reject-unsafe-link")
    run("rename", alias, "bad", reject=True)
    run("rename", source, "../bad", reject=True)
    run("rename", source, other.name, reject=True)
    assert other.read_bytes() == b"preserve" and source.read_bytes() == b"sample"
    renamed = root / "已整理.mkv"
    assert run("rename", source, renamed.name) == {"renamed": True, "target": str(renamed.resolve())}
    assert not source.exists() and renamed.read_bytes() == b"sample" and renamed.samefile(target)
    passed("rename-no-clobber")

if not __debug__:
    raise RuntimeError("assertions required")
with tempfile.TemporaryDirectory() as directory:
    exercise(Path(directory))
required = set(Path("tests/scenarios.txt").read_text().splitlines())
if not required or completed != required:
    raise SystemExit(f"scenario mismatch: {completed ^ required}")
print(f"{APP}: {len(completed)}/{len(required)} scenarios passed")
