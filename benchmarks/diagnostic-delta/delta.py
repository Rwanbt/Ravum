"""Offline view over two complete ravum-lang check --json envelopes."""
from collections import Counter, defaultdict
import json
import re


LIMITS = {"E-LIMIT-FILES", "E-LIMIT-FILE-SIZE", "E-PARSE-DEPTH",
          "E-PARSE-TOO-LARGE", "E-TYP-DEPTH", "E-TYP-SIZE", "E-OWN-LIMIT",
          "E-MOD-PATH-ESCAPE", "E-TYP-NONEXHAUSTIVE", "E-RT-STACK"}
CLIPPED = re.compile(r"\.\.\. \(\d+ more characters\) \.\.\.|^\d+ more notes not shown$")
PHASES = ("lex", "parse", "modules", "resolve", "types", "ownership", "effects")


def require(condition):
    if not condition:
        raise ValueError("incomplete or incompatible check snapshot; use full output")


def text(value):
    return isinstance(value, str) and bool(value.strip())


def natural(value):
    return type(value) is int and value >= 0


def identity(item):
    for key in ("code", "severity", "phase", "message", "file"):
        require(text(item[key]))
    require(item["severity"] in ("error", "warning"))
    require(item["code"].startswith("E-" if item["severity"] == "error" else "W-"))
    require(item["code"] not in LIMITS)
    require(item["labels"] == [] and isinstance(item["notes"], list))
    require(all(isinstance(note, str) for note in item["notes"]))
    require(not any(CLIPPED.search(s) for s in [item["message"], *item["notes"]]))
    span = item["primary"]
    require(span["file"] == item["file"])
    for unit in ("byte", "utf16", "line", "col"):
        for side in ("start", "end"):
            require(natural(span[f"{side}_{unit}"]))
    for unit in ("byte", "utf16"):
        require(span[f"start_{unit}"] <= span[f"end_{unit}"])
    start = span["start_line"], span["start_col"]
    end = span["end_line"], span["end_col"]
    require(min(*start, *end) > 0 and start <= end)
    flat = ("line", "column", "end_line", "end_column")
    require(tuple(item[k] for k in flat) == start + end)
    # Only normalize same-file suffixes emitted by json.rs; preserve raw notes.
    suffix = r" \(" + re.escape(item["file"]) + r":\d+:\d+\)$"
    key = {k: v for k, v in item.items() if k not in (*flat, "primary")}
    key["notes"] = [re.sub(suffix, " (location)", note) for note in item["notes"]]
    return json.dumps(key, sort_keys=True)


def index(report):
    require(type(report["schema_version"]) is int and report["schema_version"] == 1)
    require(report["tool"] == "ravum-lang" and report["command"] == "check")
    target, summary = report["target"], report["summary"]
    require(target["kind"] in ("file", "package") and text(target["path"]))
    require(report.get("lockfile_stale", False) is False)
    if target["kind"] == "package":
        require(report["lockfile_stale"] is False and summary["lockfile"] == "current")
    else:
        require(summary["lockfile"] == "not_applicable" and summary["crate"] == "file")
        require(summary["files"] == 1)
    require(text(summary["package"]) and text(summary["crate"]))
    context = ("tool_version", "spec_version", "profile", "dependencies_digest")
    require(all(text(report[k]) for k in context))
    require(all(report[k] == summary[k] for k in ("profile", "dependencies_digest")))
    require(natural(summary["files"]) and summary["files"] > 0)
    require(isinstance(report["diagnostics"], list))
    groups, counts = defaultdict(list), Counter()
    for i, item in enumerate(report["diagnostics"]):
        groups[identity(item)].append(i)
        counts[item["severity"]] += 1
    for level in ("error", "warning"):
        total = summary[level + "s"]
        require(natural(total) and total == counts[level])
    require(len({item["file"] for item in report["diagnostics"]}) <= summary["files"])
    failed = bool(counts["error"])
    require(report["success"] is (not failed))
    require(natural(report["exit_code"]) and report["exit_code"] == int(failed))
    require(report["status"] == ("failure" if failed else "success"))
    return (target, *(report[k] for k in context), summary["files"],
            summary["package"], summary["crate"]), groups


def compare(before, after):
    try:
        old_context, old = index(before)
        new_context, new = index(after)
    except (KeyError, TypeError, AttributeError) as exc:
        raise ValueError("malformed check snapshot; use full output") from exc
    require(old_context == new_context)
    left, right = before["diagnostics"], after["diagnostics"]
    result = {"status": after["status"], "errors": after["summary"]["errors"],
              "warnings": after["summary"]["warnings"], "persistent": [],
              "moved": [], "new": [], "not_observed": [], "ambiguous": []}
    for key in sorted(old.keys() | new.keys()):
        a, b = old[key], new[key]
        if not a:
            result["new"].extend(b)
        elif not b:
            result["not_observed"].extend(a)
        elif len(a) != 1 or len(b) != 1:
            result["ambiguous"].append([a, b])
        else:
            same = left[a[0]] == right[b[0]]
            result["persistent" if same else "moved"].append([a[0], b[0]])
    missing = {left[i]["phase"] for i in result["not_observed"]}
    failures = {d["phase"] for d in right if d["severity"] == "error"}
    result["possible_masking"] = {
        phase: [later for later in PHASES[i+1:] if later in missing]
        for i, phase in enumerate(PHASES)
        if phase in failures and missing.intersection(PHASES[i+1:])
    }
    # No current finding disappears, even in a persistent-only failure.
    result["current"] = [[d["code"], d["severity"], d["file"], d["line"], d["column"]]
                         for d in right]
    fresh = set(result["new"])
    for _, candidates in result["ambiguous"]:
        fresh.update(candidates)
    result["details"] = [[i, right[i]["message"], right[i]["notes"]] for i in sorted(fresh)]
    return result
