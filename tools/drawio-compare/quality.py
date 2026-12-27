# SPDX-License-Identifier: MPL-2.0
"""Absolute quality and save fidelity checks on the comparison job's outputs."""
import json
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

from compare import _find_png, decode_diagram_element


def expanded(path):
    root = ET.parse(path).getroot()
    if root.tag == "mxGraphModel":
        return root
    for diagram in root.findall("diagram"):
        decode_diagram_element(diagram)
    return root


def preserved(source, saved):
    """Allow additions (the edit), retaining every original subtree in order."""
    if (source.tag != saved.tag or not source.attrib.items() <= saved.attrib.items()
            or (source.text or "").strip() != (saved.text or "").strip()):
        return False
    remaining = iter(saved)
    return all(any(preserved(child, item) for item in remaining) for child in source)


def check_save(source, saved):
    before, after = expanded(source), expanded(saved)
    if before.tag == "mxGraphModel" and after.tag == "mxfile":
        after = after.find("diagram/mxGraphModel")
    return after is not None and preserved(before, after)


def failures(work, entries, scores):
    for entry in entries:
        name = entry["name"]
        modes = ["full", "notext"]
        if entry["has_edges"]:
            modes.append("lines")
        for renderer in ("drawio", "rosoom"):
            for mode in modes:
                if not _find_png(work / renderer / mode, name):
                    yield f"{name} missing {renderer}/{mode}"
        row = scores.get(name, {})
        required = {"overall": 85, "shape_edges": 70, "colour": 70}
        if entry["has_edges"]:
            required["line_paths"] = 70
        if row.get("text_position") is not None or name == "16-bpmn-bilingual":
            required["text_position"] = 70
        for field, minimum in required.items():
            value = row.get(field)
            if value is None or not minimum <= value <= 100:
                yield f"{name} {field} = {value} (minimum {minimum})"
        file = name + ".drawio"
        if not check_save(work / "variants/full" / file, work / "saved" / file):
            yield f"{name} lost or changed source XML after editing"


def main(work):
    entries = json.loads((work / "variants/variants.json").read_text(encoding="utf8"))
    report = json.loads((work / "report/scores.json").read_text(encoding="utf8"))
    scores = {row["name"]: row for row in report["diagrams"]}
    errors = list(failures(work, entries, scores))
    if not entries or set(scores) != {entry["name"] for entry in entries}:
        errors.append("Expected one score per prepared file")
    print("\n### Picture quality and save fidelity\n")
    for error in errors:
        print(f"- {error}")
        print(error, file=sys.stderr)
    if not errors:
        print(f"All {len(entries)} diagrams passed the quality floors and retained their source XML.")
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1])))
