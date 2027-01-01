#!/usr/bin/env python3
"""Local model through an Ollama server on 127.0.0.1 only (no paid API).
Settings: G2_LOCAL_MODEL (required), G2_TEMPERATURE, G2_SEED, G2_NUM_CTX."""
import json, os, sys, urllib.request

req = json.load(sys.stdin)
body = {
    "model": os.environ["G2_LOCAL_MODEL"],
    "messages": req["messages"],
    "stream": False,
    "options": {
        "temperature": float(os.environ.get("G2_TEMPERATURE", "0.2")),
        "seed": int(os.environ.get("G2_SEED", "0")) + req["meta"]["rep"],
        "num_ctx": int(os.environ.get("G2_NUM_CTX", "65536")),
    },
}
http = urllib.request.Request("http://127.0.0.1:11434/api/chat", json.dumps(body).encode(),
                              {"Content-Type": "application/json"})
with urllib.request.urlopen(http, timeout=900) as res:
    out = json.load(res)
print(json.dumps({
    "text": out["message"]["content"],
    "usage": {"input": out.get("prompt_eval_count"), "output": out.get("eval_count"),
              "cache": None, "reasoning": None},
    "runner": "ollama-local",
}))
