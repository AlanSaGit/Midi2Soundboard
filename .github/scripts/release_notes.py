"""Imprime a seção do CHANGELOG.md correspondente à versão informada."""
import re
import sys

version = sys.argv[1]
text = open("CHANGELOG.md", encoding="utf-8").read()
m = re.search(rf"(?ms)^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## \[|\Z)", text)
notes = m.group(1).strip() if m else ""
print(notes)
print()
print("---")
print("**Como instalar:** baixe o `Midi2Soundboard.exe` (ou o `.zip`) abaixo e dê dois cliques. Não precisa instalar nada.")
