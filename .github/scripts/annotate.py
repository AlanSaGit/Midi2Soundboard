"""Transforma avisos e erros do cargo em anotações do GitHub Actions."""
import os
import re
import sys

path = sys.argv[1] if len(sys.argv) > 1 else "build.log"
if not os.path.exists(path):
    sys.exit(0)
log = open(path, encoding="utf-8", errors="replace").read()
blocks = re.findall(r"(?ms)^(warning|error)(?:\[\w+\])?: .*?(?=^\s*$)", log)
full = re.findall(r"(?ms)^(?:warning|error)(?:\[\w+\])?: .*?(?=^\s*$)", log)
count = 0
for kind, text in zip(blocks, full):
    if re.match(r"warning: `[^`]+` \(bin", text) or text.startswith("error: could not compile"):
        continue
    msg = text[:3500].replace("%", "%25").replace("\r", "").replace("\n", "%0A")
    print(f"::{kind} title=cargo::{msg}")
    count += 1
    if count >= 20:
        break
