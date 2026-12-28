"""Read-only Actions timing for the final/current head of a Ravum PR."""
import io
import json
import re
import subprocess
import sys
import zipfile
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime


def get(path):
    return subprocess.check_output(["gh", "api", "repos/Rwanbt/Ravum/" + path])


def listing(path, key):
    data = json.loads(get(path + "per_page=100"))
    if len(data[key]) != data["total_count"]:
        raise ValueError(f"incomplete {key} inventory")
    return data[key]


def checkout(run):
    # Actions head_sha is NOT the PR checkout. Sample the macOS workflow.
    if run["status"] != "completed":
        return None
    with zipfile.ZipFile(io.BytesIO(get(f"actions/runs/{run['id']}/logs"))) as logs:
        commits = {match.decode() for file in logs.namelist() if "/" not in file
                   for match in re.findall(rb"(?m)^\S+Z ([a-f0-9]{40})\r?$", logs.read(file))}
    if len(commits) != 1:
        return None
    sha = commits.pop()
    tree = json.loads(get("commits/" + sha))["commit"]["tree"]["sha"]
    return dict(sha=sha, tree=tree)


def collect(run):
    if run["run_attempt"] != 1:
        raise ValueError("rerun requires separate attempt accounting")
    jobs = listing(f"actions/runs/{run['id']}/jobs?", "jobs")
    result = {k: run[k] for k in ("id", "event", "path", "created_at", "conclusion")}
    result["jobs"] = [{k: job[k] for k in ("name", "created_at", "started_at",
                                         "completed_at", "conclusion")} for job in jobs]
    if run["path"].endswith("/macos-qual.yml"):
        result["checkout"] = checkout(run)
    return result


def snapshot(number, pinned=None):
    pr = json.loads(get(f"pulls/{number}"))
    head = pinned or pr["head"]["sha"]
    runs = listing(f"actions/runs?head_sha={head}&", "workflow_runs")
    selected = [r for r in runs if r["event"] in ("push", "pull_request")
                and r["head_branch"] == pr["head"]["ref"]]
    with ThreadPoolExecutor(4) as pool:
        return dict(pr=number, head=head, runs=list(pool.map(collect, selected)))


def seconds(start, end):
    return int((datetime.fromisoformat(end) - datetime.fromisoformat(start)).total_seconds())


def timing(runs):
    origin = min(r["created_at"] for r in runs)
    jobs = [(r["path"].split("/")[-1], j) for r in runs for j in r["jobs"]
            if j["conclusion"] != "skipped" and j["started_at"]]
    done = [(path, j) for path, j in jobs if j["completed_at"] and j["conclusion"]]
    pending = [r["path"] for r in runs if not r["conclusion"]]
    result = dict(origin=origin, pending=pending, wall_s=None,
                  conclusions={str(r["id"]): r["conclusion"] for r in runs})
    if not done:
        return result

    def describe(pair):
        path, job = pair
        return dict(workflow=path, job=job["name"], conclusion=job["conclusion"],
                    elapsed_s=seconds(origin, job["completed_at"]),
                    queue_s=seconds(job["created_at"], job["started_at"]),
                    execution_s=seconds(job["started_at"], job["completed_at"]))

    ordered = sorted(done, key=lambda pair: pair[1]["completed_at"])
    result.update(first=describe(ordered[0]), latest=describe(ordered[-1]),
                  first_start_s=seconds(origin, min(j["started_at"] for _, j in jobs)),
                  max_queue_s=max(seconds(j["created_at"], j["started_at"]) for _, j in jobs))
    if not pending:
        result["wall_s"] = result["latest"]["elapsed_s"]
    return result


def report(sample):
    groups = {event: [r for r in sample["runs"] if r["event"] == event]
              for event in ("push", "pull_request")}
    push, pull = groups.values()
    if not push or not pull:
        raise ValueError("missing push or PR runs")
    common = sorted({r["path"] for r in push} & {r["path"] for r in pull})
    return dict(pr=sample["pr"], head=sample["head"], common=common,
                macos={event: [r["checkout"] for r in runs if "checkout" in r]
                       for event, runs in groups.items()},
                combined=timing(push + pull),
                **{event: timing(runs) for event, runs in groups.items()})


if __name__ == "__main__":
    for arg in sys.argv[1:]:
        number, _, head = arg.partition("@")
        if head and not re.fullmatch("[a-f0-9]{40}", head):
            raise ValueError("expected PR@full-head-sha")
        print(json.dumps(report(snapshot(int(number), head))))
