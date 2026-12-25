"""A question as Claude Code 2.1.357 draws it and answers to keys, recorded from the real one.

form.py <question.json> <log>: draws the question, then writes the answer to the log as JSON.
question.json: {"head", "title", "options": [...], "under": "Submit", "Next" or null}
"""
import json, os, sys, tty

ask, log = json.load(open(sys.argv[1])), sys.argv[2]
options, under = ask["options"], ask.get("under")
at, text, ticked = 0, "", set()
FIELD, UNDER = len(options), len(options) + 1


def draw():
    out = ["─" * 60, "  " + ask["head"], "  " + ask["title"]]
    lines = text.split("\n") if text else ["Type something else"]
    for i, name in enumerate(options + [lines[0]]):
        box = ("[✔] " if i in ticked else "[ ] ") if under else ""
        out.append(f"  {'❯' if at == i else ' '} {i + 1}. {box}{name}")
        out += [" " * (11 if under else 7) + more for more in ([name + " it is"] if i < FIELD else lines[1:])]
    if under:
        out.append(f"  {'❯' if at == UNDER else ' '}    {under}")
    enter = "enter to confirm" if under else "enter to submit"
    keys = f"{enter} · ctrl+g to edit in Vim" if at == FIELD else "enter to confirm" if at == UNDER else "space to toggle" if under else "enter to select"
    out.append(f"  ↑/↓ to navigate · {keys} · esc to cancel")
    sys.stdout.write("\x1b[2J\x1b[H" + "\r\n".join(out) + "\r\n")
    sys.stdout.flush()


def answer(what):
    with open(log, "a") as out:
        out.write(json.dumps(what, ensure_ascii=False) + "\n")
    sys.stdout.write("\x1b[?2004l\x1b[2J\x1b[Hanswered\r\n")
    sys.stdout.flush()
    os.read(0, 1)


def toggle(i):
    ticked.symmetric_difference_update({i})


tty.setraw(0)
sys.stdout.write("\x1b[?2004h")
draw()
data = b""
while True:
    data += os.read(0, 65536)
    while data:
        if data.startswith(b"\x1b[200~"):
            if b"\x1b[201~" not in data:
                break
            pasted, data = data[6:].split(b"\x1b[201~", 1)
            if at == FIELD:
                text += pasted.decode().replace("\r", "\n")
                ticked.add(FIELD)
        elif data[:3] in (b"\x1b[A", b"\x1b[B"):
            at = max(0, min(at + (1 if data[2:3] == b"B" else -1), UNDER if under else FIELD))
            data = data[3:]
        elif data[:1] == b"\r":
            data = data[1:]
            if at == UNDER:
                answer([(options + [text])[i] for i in sorted(ticked)])
            elif at == FIELD and under:
                at = UNDER
            elif at == FIELD and text:
                answer(text)
            elif at < FIELD and not under:
                answer(options[at])
        elif at == FIELD:
            text += data.decode(errors="replace")
            data = b""
        else:
            key, data = data[:1], data[1:]
            if at < FIELD and key.isdigit() and 0 < int(key) <= FIELD + 1:
                n = int(key) - 1
                if under:
                    toggle(n)
                elif n == FIELD:
                    at = FIELD
                else:
                    answer(options[n])
        draw()
