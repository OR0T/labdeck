# Reading the end of a large transcript

Measured 2026-11-25 on the research server, release build, file in the page cache.

| | target | measured |
|---|---|---|
| last 50 items of a 400 MB transcript | 200 ms | median 8.3 ms, p95 13.5 ms |
| extra memory for that read | 20 MB | 5.7 MB at peak |

How to repeat:

```
python3 scripts/perf/big_transcript.py /path/on/fast/disk/big.jsonl 400
cargo run --release --example tail_bench -- /path/on/fast/disk/big.jsonl 50
```

The file is made up by the script. About 30 % of its records are large bookkeeping lines
(2 000 to 60 000 words each), which is heavier than the real transcripts sampled for their
structure. With that mix one read stops at the 8 MB scan budget after finding 39 items and
returns a cursor for the rest; the app asks again when it needs more.

The time does not depend on file size: `read_tail` seeks to the end and reads backwards.
A cold cache adds the disk time for at most 8 MB.
