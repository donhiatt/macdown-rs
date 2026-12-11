#!/usr/bin/env python3
"""Builds resources/locales/<lang>.json from MacDown's Objective-C .lproj files.

MacDown's translations are keyed by Interface Builder object ids, but each
entry carries its English text in the comment above it. We key on that
English text (gettext style), so the Rust UI just looks up its own English
label. Usage: gen_locales.py /path/to/macdown/MacDown/Localization out_dir
"""
import json, os, re, sys, collections

src, out = sys.argv[1], sys.argv[2]
os.makedirs(out, exist_ok=True)

COMMENT = re.compile(r'/\*\s*Class = "[^"]*";\s*(?:title|label|text|placeholderString|toolTip|headerTitle|alternateTitle) = "((?:[^"\\]|\\.)*)";')
ENTRY = re.compile(r'^"([^"]+)"\s*=\s*"((?:[^"\\]|\\.)*)";')
UNESC = lambda s: s.replace('\\"', '"').replace('\\n', '\n').replace('\\\\', '\\')
# Directory name -> language tag we use at runtime.
RENAME = {"da-DK": "da", "it-IT": "it", "ko-KR": "ko", "nb-NO": "nb", "nl-NL": "nl",
          "pt-BR": "pt-BR", "ru-RU": "ru", "sk-SK": "sk", "de-DE": "de",
          "zh-Hans": "zh-Hans", "zh-Hant": "zh-Hant"}
PLURALS = {"WORDS_PLURAL_STRING": "words", "CHARACTERS_PLURAL_STRING": "characters",
           "CHARACTERS_NO_SPACES_PLURAL_STRING": "characters_no_spaces"}

merged = {}
for d in sorted(os.listdir(src)):
    if not d.endswith(".lproj") or d == "Base.lproj":
        continue
    lang = RENAME.get(d[:-6], d[:-6])
    votes = collections.defaultdict(collections.Counter)
    plurals = {}
    for f in sorted(os.listdir(os.path.join(src, d))):
        if not f.endswith(".strings"):
            continue
        try:
            lines = open(os.path.join(src, d, f), encoding="utf-8").read().splitlines()
        except UnicodeDecodeError:
            continue
        english = None
        for line in lines:
            m = COMMENT.search(line)
            if m:
                english = UNESC(m.group(1)); continue
            e = ENTRY.match(line)
            if not e:
                continue
            key, val = e.group(1), UNESC(e.group(2))
            if key in PLURALS:
                if ";" in val:
                    plurals[PLURALS[key]] = val.split(";")
            elif english and val.strip() and not key.startswith("JJ_"):
                votes[english][val] += 1
            english = None
    table = {k: c.most_common(1)[0][0] for k, c in votes.items() if c.most_common(1)[0][0] != k}
    if lang == "en":
        table = {}
    # Regional and plain directories for one language (da + da-DK) merge;
    # the larger table wins ties.
    cur = merged.setdefault(lang, {"strings": {}, "plurals": {}})
    for k, v in table.items():
        cur["strings"].setdefault(k, v)
    for k, v in plurals.items():
        cur["plurals"].setdefault(k, v)

for lang, doc in merged.items():
    if not doc["strings"] and not doc["plurals"]:
        continue
    with open(os.path.join(out, lang + ".json"), "w", encoding="utf-8") as fh:
        json.dump(doc, fh, ensure_ascii=False, indent=1, sort_keys=True)
    print(lang, len(doc["strings"]), "strings", len(doc["plurals"]), "plurals")
