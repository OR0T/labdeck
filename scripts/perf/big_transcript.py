#!/usr/bin/env python3
"""Writes a made-up Claude Code transcript of a given size, for timing.

usage: big_transcript.py OUTPUT [SIZE_MB]

The mix of line kinds follows what real transcripts contain: mostly bookkeeping
lines (some of them large), with conversation lines in between.
"""
import json
import random
import sys

out = sys.argv[1]
target = int(sys.argv[2] if len(sys.argv) > 2 else 400) * 1024 * 1024
random.seed(7)
words = "모델 학습 결과 정리 합성 배치 타이밍 면적 the of and layout timing report check run".split()


def text(n):
    return " ".join(random.choice(words) for _ in range(n))


def record(kind, content, n):
    return {"type": kind, "uuid": f"{kind[0]}{n}", "timestamp": "2026-11-25T01:02:03.000Z",
            "isSidechain": False, "message": {"role": kind, "content": content}}


written = 0
n = 0
with open(out, "w", encoding="utf-8") as f:
    while written < target:
        n += 1
        roll = random.random()
        if roll < 0.30:
            rec = {"type": "api-request-blob", "uuid": f"b{n}", "blob": text(random.randint(2000, 60000))}
        elif roll < 0.55:
            rec = {"type": random.choice(["attachment", "mode", "queue-operation", "system"]), "uuid": f"x{n}", "data": text(40)}
        elif roll < 0.65:
            rec = record("user", text(random.randint(5, 80)), n)
        elif roll < 0.75:
            rec = record("assistant", [{"type": "text", "text": text(random.randint(20, 400))}], n)
        elif roll < 0.80:
            rec = record("assistant", [{"type": "thinking", "thinking": text(random.randint(50, 600))}], n)
        else:
            tool = f"toolu_{n}"
            rec = record("assistant", [{"type": "tool_use", "id": tool, "name": "Bash", "input": {"command": text(12)}}], n)
            line = json.dumps(rec, ensure_ascii=False, separators=(",", ":")) + "\n"
            f.write(line)
            written += len(line.encode())
            rec = record("user", [{"type": "tool_result", "tool_use_id": tool, "content": text(random.randint(10, 3000)), "is_error": False}], n)
        line = json.dumps(rec, ensure_ascii=False, separators=(",", ":")) + "\n"
        f.write(line)
        written += len(line.encode())
print(f"{out}: {written / 1048576:.0f} MB, {n} records")
