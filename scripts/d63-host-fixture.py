"""Prepare or verify a real D63 host export; never overwrite the committed capture.

prepare --out NEW_DIR copies the tracked input and decompresses the exact bundled
card snapshot. Run the documented ignored hm-app exporter separately, then use
verify --out DIR. Only the four enumerated processing-clock leaves may differ.
"""
import argparse
import copy
import gzip
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "crates/hm-browser/fixtures"
CLOCKS = {
    "/phases/1/frame/game/turnStartedAt": "accepted",
    "/phases/2/frame/game/turnStartedAt": "known-edges-and-discover",
    "/phases/3/frame/game/turnStartedAt": "hand-left",
    "/phases/4/frame/game/turnStartedAt": "assembled",
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def require(ok, message):
    if not ok:
        raise ValueError(message)


def read_json(path):
    return json.loads(path.read_bytes())


def inputs():
    metadata = read_json(FIXTURES / "d63-host-provenance.json")
    source = (FIXTURES / "d63-host-input.json").read_bytes()
    capture_bytes = (FIXTURES / "d63-host-projection.json").read_bytes()
    require(sha(source) == metadata["input_sha256"], "tracked input SHA differs")
    require(sha(capture_bytes) == metadata["projection_sha256"], "tracked capture SHA differs")
    packed = (ROOT / metadata["cards"]["path"]).read_bytes()
    require(sha(packed) == metadata["cards"]["gzip_sha256"], "bundled card gzip SHA differs")
    cards = gzip.decompress(packed)
    require(sha(cards) == metadata["cards"]["json_sha256"], "unpacked card SHA differs")
    require(json.loads(cards)["build"] == metadata["cards"]["build"], "card build differs")
    disk_rules = sorted(
        f"data/rules/{p.name}" for p in (ROOT / "data/rules").glob("*.json") if p.is_file()
    )
    require(
        sorted(metadata["rule_inputs"].keys()) == disk_rules,
        "rule_inputs set differs from data/rules/*.json",
    )
    for path, expected in metadata["rule_inputs"].items():
        require(sha((ROOT / path).read_bytes()) == expected, "rule input differs: " + path)
    tags = metadata["derived_tags"]
    require(sha((ROOT / tags["path"]).read_bytes()) == tags["sha256"], "derived tags differ")
    variations = metadata["clock_variations"]
    require(
        len(variations) == len(CLOCKS)
        and {x["pointer"]: x["phase"] for x in variations} == CLOCKS,
        "processing-clock exception set differs",
    )
    capture = json.loads(capture_bytes)
    require(capture["input"] == json.loads(source), "capture is not from tracked input")
    return source, cards, capture


def differences(left, right, pointer=""):
    if type(left) is not type(right):
        return [{"pointer": pointer, "expected": left, "actual": right}]
    out = []
    if isinstance(left, dict):
        for key in sorted(left.keys() | right.keys()):
            child = pointer + "/" + key.replace("~", "~0").replace("/", "~1")
            if key not in left or key not in right:
                out.append({"pointer": child, "missing": "expected" if key not in left else "actual"})
            else:
                out.extend(differences(left[key], right[key], child))
    elif isinstance(left, list):
        if len(left) != len(right):
            out.append({"pointer": pointer, "expected_length": len(left), "actual_length": len(right)})
        for index, (a, b) in enumerate(zip(left, right)):
            out.extend(differences(a, b, pointer + "/" + str(index)))
    elif left != right:
        out.append({"pointer": pointer, "expected": left, "actual": right})
    return out


def compare(expected, actual):
    for pointer, phase in CLOCKS.items():
        index = int(pointer.split("/")[2])
        for item in (expected, actual):
            row = item["phases"][index]
            value = row["frame"]["game"]["turnStartedAt"]
            require(row["phase"] == phase, "clock exception phase mismatch: " + pointer)
            require(type(value) is int and value > 0, "clock must be positive integer milliseconds: " + pointer)
    delta = differences(expected, actual)
    return [d for d in delta if d["pointer"] not in CLOCKS], [d for d in delta if d["pointer"] in CLOCKS]


def selftest(capture):
    altered = copy.deepcopy(capture)
    for pointer in CLOCKS:
        altered["phases"][int(pointer.split("/")[2])]["frame"]["game"]["turnStartedAt"] += 1
    bad, clocks = compare(capture, altered)
    require(not bad and len(clocks) == 4, "exact clock positive control")
    altered["phases"][1]["frame"]["game"]["turn"] += 1
    bad, _ = compare(capture, altered)
    require(len(bad) == 1 and bad[0]["pointer"] == "/phases/1/frame/game/turn", "game sibling must not be ignored")
    altered = copy.deepcopy(capture)
    altered["phases"][0]["queries"][0]["reply"]["highlight"]["targets"][0]["zone"] = "board"
    bad, _ = compare(capture, altered)
    require(len(bad) == 1 and bad[0]["pointer"].endswith("/zone"), "target mutation must fail")
    altered = copy.deepcopy(capture)
    altered["phases"][1]["frame"]["game"]["turnStartedAt"] = True
    try:
        compare(capture, altered)
    except ValueError:
        return
    raise ValueError("boolean is not a clock integer")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["prepare", "verify", "check-inputs", "selftest"])
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    source, cards, capture = inputs()
    if args.mode == "check-inputs":
        print("Tracked host fixture, card build, rule and tag identities match.")
        return
    if args.mode == "selftest":
        selftest(capture)
        print("Exact clock exceptions accepted; adjacent game, target and invalid clock changes rejected.")
        return
    require(args.out is not None, "--out is required")
    out = args.out.resolve()
    if args.mode == "prepare":
        require(not out.exists(), "prepare requires a new output directory")
        out.mkdir(parents=True)
        (out / "input.json").write_bytes(source)
        (out / "cards-snapshot.json").write_bytes(cards)
        print(f"Prepared {out}; run the ignored exporter with HM_D63_EXPORT_DIR set to this path.")
        return
    require((out / "input.json").read_bytes() == source, "actual export input bytes differ")
    require((out / "cards-snapshot.json").read_bytes() == cards, "actual export card bytes differ")
    actual_path = out / "host-projection.json"
    actual = read_json(actual_path)
    bad, clocks = compare(capture, actual)
    receipt = {"pass": not bad, "input_sha256": sha(source), "actual_projection_sha256": sha(actual_path.read_bytes()),
               "committed_projection_sha256": sha((FIXTURES / "d63-host-projection.json").read_bytes()),
               "clock_differences": clocks, "unexpected_differences": bad,
               "scope": "all values and types compared; only four enumerated positive integer wall-clock leaves may vary; fixture never rewritten"}
    (out / "comparison.json").write_bytes((json.dumps(receipt, ensure_ascii=False, indent=2) + "\n").encode())
    require(not bad, "unexpected actual host differences; see comparison.json")
    print(json.dumps({"pass": True, "clock_differences": len(clocks), "unexpected_differences": 0}))


if __name__ == "__main__":
    main()
