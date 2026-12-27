"""A question as Claude Code 2.1.357 draws it and answers to keys, recorded from the real one.

form.py <question.json> <log>: draws the question, then writes the answer to the log as JSON.
question.json: {"head", "title", "options": [...], "under": "Submit", "Next" or null}
or, for a form of several, {"questions": [{"tab", "title", "options", "under"}, ...]}: it has a tab
for each and one that hands the answers in, ←/→ go between them (recorded from 2.1.358). The log
then gets the answers by tab. Esc writes "cancelled".
"""
import json, os, sys, tty

ask, log = json.load(open(sys.argv[1])), sys.argv[2]
many = "questions" in ask
questions = ask["questions"] if many else [ask]
tab, at = 0, 0
texts, ticks, chosen = [""] * len(questions), [set() for _ in questions], {}


def answered(i):
    return bool(ticks[i]) if questions[i].get("under") else i in chosen


def shown(i):
    """The answer of a question, as it is handed in."""
    q = questions[i]
    every = q["options"] + [texts[i]]
    return [every[n] for n in sorted(ticks[i])] if q.get("under") else chosen.get(i)


def head():
    if not many:
        return "  " + ask["head"]
    names = [q["tab"] + (" ✔" if answered(i) else "") for i, q in enumerate(questions)] + ["Submit"]
    return "  \x1b[1mAsk \x1b[0m" + " ".join(f"\x1b[1;7m {n} \x1b[0m" if i == tab else f" {n} " for i, n in enumerate(names))


def draw():
    out = ["─" * 60, head()]
    if tab == len(questions):
        out += [f"  {q['tab'] + ':':8} {', '.join([shown(i)] if isinstance(shown(i), str) else shown(i) or []) or 'Not answered'}" for i, q in enumerate(questions)]
        out += [f"  {'❯' if at == i else ' '} {i + 1}. {name}" for i, name in enumerate(["Submit answers", "Cancel"])]
        out.append("  ↑/↓ to navigate · ←/→ to switch · enter to select · esc to cancel")
    else:
        q = questions[tab]
        options, under, text = q["options"], q.get("under"), texts[tab]
        out.append("  " + q["title"])
        lines = text.split("\n") if text else ["Type something else"]
        for i, name in enumerate(options + [lines[0]]):
            box = ("[✔] " if i in ticks[tab] else "[ ] ") if under else ""
            mark = " ✔" if not under and chosen.get(tab) == name else ""
            out.append(f"  {'❯' if at == i else ' '} {i + 1}. {box}{name}{mark}")
            out += [" " * (11 if under else 7) + more for more in ([name + " it is"] if i < len(options) else lines[1:])]
        if under:
            out.append(f"  {'❯' if at == len(options) + 1 else ' '}    {under}")
        field, below = at == len(options), at == len(options) + 1
        enter = "enter to confirm" if under else "enter to submit"
        switch = "←/→ to switch · " if many and not field and not below else ""
        keys = f"{enter} · ctrl+g to edit in Vim" if field else "enter to confirm" if below else switch + ("space to toggle" if under else "enter to select")
        out.append(f"  ↑/↓ to navigate · {keys} · esc to cancel")
    sys.stdout.write("\x1b[2J\x1b[H" + "\r\n".join(out) + "\r\n")
    sys.stdout.flush()


def answer(what):
    with open(log, "a") as out:
        out.write(json.dumps(what, ensure_ascii=False) + "\n")
    sys.stdout.write("\x1b[?2004l\x1b[2J\x1b[Hanswered\r\n")
    sys.stdout.flush()
    os.read(0, 1)


def go(to):
    global tab, at
    tab, at = max(0, min(to, len(questions))), 0


def done(value):
    """One question is answered."""
    if not many:
        answer(value)
    else:
        chosen[tab] = value
        go(tab + 1)


tty.setraw(0)
sys.stdout.write("\x1b[?2004h")
draw()
data = b""
while True:
    data += os.read(0, 65536)
    while data:
        review = tab == len(questions)
        options = ["Submit answers"] if review else questions[tab]["options"]
        under = None if review else questions[tab].get("under")
        field, below = -1 if review else len(options), -1 if review else len(options) + 1
        if data.startswith(b"\x1b[200~"):
            if b"\x1b[201~" not in data:
                break
            pasted, data = data[6:].split(b"\x1b[201~", 1)
            if at == field:
                texts[tab] += pasted.decode().replace("\r", "\n")
                ticks[tab].add(field)
        elif data[:3] in (b"\x1b[A", b"\x1b[B"):
            last = 1 if review else below if under else field
            at = max(0, min(at + (1 if data[2:3] == b"B" else -1), last))
            data = data[3:]
        elif data[:3] in (b"\x1b[C", b"\x1b[D"):
            # In the field and on the line under the choices they do not switch.
            if many and at != field and at != below:
                go(tab + (1 if data[2:3] == b"C" else -1))
            data = data[3:]
        elif data == b"\x1b":
            data = b""
            answer("cancelled")
        elif data[:1] == b"\r":
            data = data[1:]
            if review:
                answer({q["tab"]: shown(i) for i, q in enumerate(questions) if answered(i)} if at == 0 else "cancelled")
            elif at == below:
                if many:
                    go(tab + 1)
                else:
                    answer(shown(tab))
            elif at == field and under:
                at = below
            elif at == field and texts[tab]:
                done(texts[tab])
            elif at < field and not under:
                done(options[at])
        elif at == field:
            texts[tab] += data.decode(errors="replace")
            data = b""
        else:
            key, data = data[:1], data[1:]
            if not key.isdigit():
                pass
            elif review:
                if key == b"1":
                    answer({q["tab"]: shown(i) for i, q in enumerate(questions) if answered(i)})
                elif key == b"2":
                    answer("cancelled")
            elif at < field and 0 < int(key) <= field + 1:
                n = int(key) - 1
                if under:
                    ticks[tab].symmetric_difference_update({n})
                elif n == field and not texts[tab]:
                    at = field
                else:
                    # A field with a text in it is taken by its number as any choice is.
                    done(texts[tab] if n == field else options[n])
        draw()
