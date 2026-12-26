#!/usr/bin/env python3
"""Local model through an OpenAI-compatible server, loopback only (no paid API).
Settings: G2_LOCAL_URL (default http://127.0.0.1:8081/v1), G2_LOCAL_MODEL (default: the server's
first model), G2_TEMPERATURE, G2_SEED, G2_MAX_TOKENS, G2_RAW_DIR (keeps every exchange; keep it
outside the repository, the server names the model in its replies)."""
import json, os, sys, time, urllib.parse, urllib.request

LOOPBACK = {"127.0.0.1", "localhost", "::1"}


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


base = os.environ.get("G2_LOCAL_URL", "http://127.0.0.1:8081/v1").rstrip("/")
if urllib.parse.urlsplit(base).hostname not in LOOPBACK:
    sys.exit("refusing a non-loopback model endpoint")
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect)


def call(path, body=None):
    data = None if body is None else json.dumps(body).encode()
    http = urllib.request.Request(base + path, data, {"Content-Type": "application/json"})
    with opener.open(http, timeout=900) as res:
        return json.load(res)


req = json.load(sys.stdin)
meta = req["meta"]
params = {
    "temperature": float(os.environ.get("G2_TEMPERATURE", "0.2")),
    "seed": int(os.environ.get("G2_SEED", "0")) + meta["rep"],
    "top_p": 0.95, "top_k": 20, "min_p": 0,
    "max_tokens": int(os.environ.get("G2_MAX_TOKENS", "8192")),
    # A prompt cache would make the time of a run depend on the runs before it.
    "cache_prompt": False,
}
body = {"model": os.environ.get("G2_LOCAL_MODEL") or call("/models")["data"][0]["id"],
        "messages": req["messages"], "stream": False, **params}
out = call("/chat/completions", body)
choice, usage = out["choices"][0], out.get("usage") or {}
if os.environ.get("G2_RAW_DIR"):
    name = f"{meta['task']}-{meta.get('condition', meta['lang'])}-r{meta['rep']}-c{meta['cycle']}-{time.time_ns()}.json"
    with open(os.path.join(os.environ["G2_RAW_DIR"], name), "x") as raw:
        json.dump({"request": body, "response": out}, raw)
print(json.dumps({
    "text": choice["message"].get("content") or "",
    "usage": {"input": usage.get("prompt_tokens"), "output": usage.get("completion_tokens"),
              "cache": (usage.get("prompt_tokens_details") or {}).get("cached_tokens"),
              "reasoning": None, "truncated_replies": int(choice.get("finish_reason") == "length")},
    "runner": "openai-compatible-local " + " ".join(f"{k}={v}" for k, v in params.items() if k != "seed"),
}))
