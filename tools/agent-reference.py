#!/usr/bin/env python3
"""Write the reference that test agents get: SPEC.md without any program that copies memory (DECISIONS D16)."""
import re
import sys
from pathlib import Path

spec = (Path(__file__).parent.parent / "SPEC.md").read_text()
blocks = {m[2]: m[1] for m in re.finditer(r"(```tenon\nblock (\w+)\n.*?```\n)", spec, re.S)}
spec = spec.replace(blocks["copy"], blocks["find_byte"], 1)
# The error report quotes the broken copy, so use the same slip in find_byte.
start, end = spec.index('```json\n{"v":1,"ok":false,'), spec.index("- `ok` is true only when")
report = """```json
{"v":1,"ok":false,
 "blocks":[{"id":"find_byte","rev":"<16 hex>","crev":"<16 hex>","level":null,"contract":"strong","tests":null,"mutants":null,
   "errors":[{"code":"E-INV","line":16,"text":"inv rax < n",
     "message":"`rax < n` can be false after a pass through the loop",
     "example":{"kind":"run","in":{"n":1,"want":0},"mem":{"buf":"01"},"at":{"rax":1}},
     "repairs":[{"edits":[{"line":23,"from":"jbe @next","to":"jb @next"}],"checked":true}]}]}],
 "trusted":[],
 "assumed":["instruction-model","encoder","checker","solver","caller-regions-valid","no-concurrent-writes","stack-available","headers-unlogged"]}
```

"""
spec = spec[:start] + report + spec[end:]
start, end = spec.index("## 12. More examples"), spec.index("## 13. ")
spec = spec[:start] + "## 12. More examples\n\nNone in this copy.\n\n" + spec[end:]
for word in ("block copy", "src[i]", "byte [rsi + rcx]", "read_msg", "copy_over"):
    if word in spec:
        sys.exit(f"the reference still contains `{word}`")
sys.stdout.write(spec)
