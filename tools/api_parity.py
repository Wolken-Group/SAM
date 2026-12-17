#!/usr/bin/env python3
"""S.A.M. – Abgleich der PowerShell-Fassung (bis 19.2) mit der Rust-Fassung (Meilenstein 8).

Statische Prüfungen (ohne Server, nur Quelltexte):
  routes     Routentabelle: Reihenfolge, Methode, Muster, Zugriff, Handler (lib/Http.ps1 ↔ src/http/routes.rs)
  handlers   jeder Handler hat eine Rust-Funktion gleichen Namens in snake_case (src/api/dispatch.rs)
  defaults   eingebaute Standardwerte (Common.ps1 Read-AppConfig ↔ src/config.rs defaults())
  messages   Texte aller Stop-Api-Aufrufe (Status, Text, Code) kommen in der Rust-Fassung vor
  frontend   jeder API-Aufruf in www/*.js trifft eine Route (Methode und Pfad)
  changes    bewusst geänderte Texte (Liste INTENTIONAL_CHANGES): alter Text steht in der PowerShell-Fassung, neuer in der
             Rust-Fassung, der alte dort nicht mehr; API-Texte stehen auch in tools/api_compare_scenario.json
             (expectedDifferences). Solche Texte gelten nicht als Abweichung, werden aber als „bewusst geändert“ gelistet.

Mit --emit schreibt das Werkzeug die aus den PowerShell-Quellen abgeleiteten Erwartungen nach tests/m8_expected.json;
der Test tests/m8_contract.rs prüft damit den laufenden Rust-Server (Routen ohne Anmeldung, 404/405, CSRF,
Einstellungen samt Standardwerten, Aufrufe der Oberfläche).

Aufruf:  python3 tools/api_parity.py --ps-src /pfad/zu/Bibliothek-19.2.0/Bibliothek [--emit] [--verbose]
Exit-Code 0 = keine Abweichung, 1 = Abweichungen (Liste auf der Standardausgabe).
"""
import argparse
import json
import re
import sys
from pathlib import Path

# ---------------------------------------------------------------------------------------------------------------------
# PowerShell-Literale (Hashtabellen, Arrays, Zeichenketten, Zahlen, $true/$false/$null) in Python-Werte übersetzen
# ---------------------------------------------------------------------------------------------------------------------


class PsParseError(Exception):
    pass


class PsLit:
    def __init__(self, text, pos=0):
        self.t = text
        self.i = pos

    def err(self, msg):
        line = self.t.count('\n', 0, self.i) + 1
        raise PsParseError(f'{msg} (Zeile {line}: {self.t[self.i:self.i + 60]!r})')

    def skip(self, newlines=True, extra=''):
        t = self.t
        while self.i < len(t):
            c = t[self.i]
            if c in ' \t\r' or (newlines and c == '\n') or c in extra:
                self.i += 1
            elif c == '#':
                while self.i < len(t) and t[self.i] != '\n':
                    self.i += 1
            elif t.startswith('<#', self.i):
                j = t.find('#>', self.i)
                self.i = len(t) if j < 0 else j + 2
            elif c == '`' and self.i + 1 < len(t) and t[self.i + 1] in '\r\n':
                self.i += 2
            else:
                break

    def value(self):
        self.skip()
        t = self.t
        if t.startswith('[ordered]', self.i):
            self.i += len('[ordered]')
            return self.value()
        if t.startswith('@{', self.i):
            self.i += 2
            return self.hashtable()
        if t.startswith('@(', self.i):
            self.i += 2
            return self.array(')')
        c = t[self.i]
        if c == "'":
            return self.sq()
        if c == '"':
            return self.dq()
        if c == '(':
            self.i += 1
            v = self.array(')')
            return v[0] if len(v) == 1 else v
        if c == ',':
            self.i += 1
            return [self.value()]
        m = re.compile(r'\$(true|false|null)\b', re.I).match(t, self.i)
        if m:
            self.i = m.end()
            return {'true': True, 'false': False, 'null': None}[m.group(1).lower()]
        m = re.compile(r'-?\d+(\.\d+)?').match(t, self.i)
        if m:
            self.i = m.end()
            return float(m.group(0)) if m.group(1) else int(m.group(0))
        self.err('Wert erwartet')

    def sq(self):
        t = self.t
        self.i += 1
        out = []
        while True:
            j = t.find("'", self.i)
            if j < 0:
                self.err('Zeichenkette ohne Ende')
            out.append(t[self.i:j])
            if t.startswith("''", j):
                out.append("'")
                self.i = j + 2
            else:
                self.i = j + 1
                return ''.join(out)

    def dq(self):
        t = self.t
        self.i += 1
        out = []
        while self.i < len(t):
            c = t[self.i]
            if c == '`':
                n = t[self.i + 1]
                out.append({'n': '\n', 't': '\t', 'r': '\r', '0': '\0'}.get(n, n))
                self.i += 2
            elif c == '"':
                if t.startswith('""', self.i):
                    out.append('"')
                    self.i += 2
                else:
                    self.i += 1
                    s = ''.join(out)
                    if '$' in s:
                        self.err('Zeichenkette mit Variablen')
                    return s
            else:
                out.append(c)
                self.i += 1
        self.err('Zeichenkette ohne Ende')

    def hashtable(self):
        d = {}
        while True:
            self.skip(extra=';')
            if self.i >= len(self.t):
                self.err('Hashtabelle ohne Ende')
            if self.t[self.i] == '}':
                self.i += 1
                return d
            if self.t[self.i] in "'\"":
                k = self.sq() if self.t[self.i] == "'" else self.dq()
            else:
                m = re.compile(r'[A-Za-z_][A-Za-z0-9_.]*').match(self.t, self.i)
                if not m:
                    self.err('Schlüssel erwartet')
                k = m.group(0)
                self.i = m.end()
            self.skip(newlines=False)
            if self.t[self.i] != '=':
                self.err('= erwartet')
            self.i += 1
            d[k] = self.value()

    def array(self, close):
        out = []
        while True:
            self.skip(extra=',;')
            if self.i >= len(self.t):
                self.err('Array ohne Ende')
            if self.t[self.i] == close:
                self.i += 1
                return out
            out.append(self.value())


def ps_literal_after(text, marker):
    """Wert des Literals nach `marker` (z. B. '$defaults = ')"""
    i = text.index(marker) + len(marker)
    return PsLit(text, i).value()


# ---------------------------------------------------------------------------------------------------------------------
# Rust-Quellen: Zeichenkettenliterale, Routentabelle, Standardwerte
# ---------------------------------------------------------------------------------------------------------------------

def rust_string_literals(text):
    """Alle Zeichenkettenliterale (normal und roh) einer Rust-Datei, Escapes aufgelöst; Kommentare übersprungen"""
    out = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith('//', i):
            j = text.find('\n', i)
            i = n if j < 0 else j
        elif text.startswith('/*', i):
            j = text.find('*/', i)
            i = n if j < 0 else j + 2
        elif c == 'r' and re.match(r'r#*"', text[i:i + 10]) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == '_')):
            m = re.match(r'r(#*)"', text[i:])
            hashes = m.group(1)
            start = i + len(m.group(0))
            end = text.find('"' + hashes, start)
            out.append(text[start:end])
            i = end + 1 + len(hashes)
        elif c == 'b' and text.startswith('b"', i):
            i += 1
        elif c == '"':
            j = i + 1
            buf = []
            while j < n and text[j] != '"':
                if text[j] == '\\':
                    e = text[j + 1]
                    if e == 'n':
                        buf.append('\n')
                    elif e == 't':
                        buf.append('\t')
                    elif e == 'r':
                        buf.append('\r')
                    elif e == '0':
                        buf.append('\0')
                    elif e == 'u':
                        m = re.match(r'\\u\{([0-9a-fA-F]+)\}', text[j:])
                        buf.append(chr(int(m.group(1), 16)))
                        j += len(m.group(0))
                        continue
                    elif e == '\n':
                        j += 2
                        while j < n and text[j] in ' \t\r\n':
                            j += 1
                        continue
                    else:
                        buf.append(e)
                    j += 2
                else:
                    buf.append(text[j])
                    j += 1
            out.append(''.join(buf))
            i = j + 1
        elif c == "'":
            # Zeichenliteral oder Lebenszeit überspringen
            m = re.match(r"'(\\.|[^'\\])'", text[i:i + 12]) or re.match(r"'\\u\{[0-9a-fA-F]+\}'", text[i:i + 14])
            i += len(m.group(0)) if m else 1
        else:
            i += 1
    return out


def strip_rust_comments(text):
    out = []
    i, n = 0, len(text)
    while i < n:
        if text.startswith('//', i):
            j = text.find('\n', i)
            i = n if j < 0 else j
        elif text[i] == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == '\\' else 1
            out.append(text[i:j + 1])
            i = j + 1
        else:
            out.append(text[i])
            i += 1
    return ''.join(out)


def rust_defaults(rs):
    t = (rs / 'src' / 'config.rs').read_text(encoding='utf-8')
    i = t.index('pub fn defaults()')
    i = t.index('json!(', i) + len('json!(')
    depth = 0
    j = i
    in_str = False
    while j < len(t):
        ch = t[j]
        if in_str:
            if ch == '\\':
                j += 1
            elif ch == '"':
                in_str = False
        elif ch == '"':
            in_str = True
        elif ch in '({[':
            depth += 1
        elif ch in ')}]':
            depth -= 1
            if depth == 0:
                break
        j += 1
    s = strip_rust_comments(t[i:j + 1])
    s = re.sub(r',(\s*[}\]])', r'\1', s)
    return json.loads(s)


def rust_routes(rs):
    t = (rs / 'src' / 'http' / 'routes.rs').read_text(encoding='utf-8')
    rx = re.compile(r'\(\s*"([A-Z]+)",\s*r#*"(.*?)"#*,\s*"([^"]+)",\s*"([^"]+)"\s*\)')
    return [{'method': m.group(1), 'path': m.group(2), 'auth': m.group(3), 'handler': m.group(4)} for m in rx.finditer(t)]


def snake(name):
    """Invoke-ApiItemCreate → invoke_api_item_create (wie tools/gen_dispatch.py)"""
    s = name.replace('-', '_')
    s = re.sub(r'([a-z0-9])([A-Z])', r'\1_\2', s)
    s = re.sub(r'([A-Z]+)([A-Z][a-z])', r'\1_\2', s)
    return s.lower()


# ---------------------------------------------------------------------------------------------------------------------
# PowerShell-Quellen
# ---------------------------------------------------------------------------------------------------------------------

def ps_routes(ps):
    t = (ps / 'lib' / 'Http.ps1').read_text(encoding='utf-8-sig')
    body = t[t.index('function Initialize-Routes'):t.index('$routes = New-Object')]
    inv = re.search(r"\$inv = '([^']*)'", body).group(1)
    grp = re.search(r"\$grp = '([^']*)'", body).group(1)
    out = []
    for m in re.finditer(r"@\('([A-Z]+)',\s*(\"[^\"]*\"|'[^']*'),\s*'([^']+)',\s*'([^']+)'\)", body):
        p = m.group(2)[1:-1]
        if m.group(2).startswith('"'):
            p = p.replace('$inv', inv).replace('$grp', grp)
            if '$' in p:
                raise SystemExit(f'Unbekannte Variable im Routenmuster: {p}')
        out.append({'method': m.group(1), 'path': p, 'auth': m.group(3), 'handler': m.group(4)})
    return out


def ps_defaults(ps):
    t = (ps / 'lib' / 'Common.ps1').read_text(encoding='utf-8-sig')
    i = t.index('function Read-AppConfig')
    d = ps_literal_after(t[i:], '$defaults = ')
    for c in INTENTIONAL_DEFAULTS:  # bewusst geänderte Standardwerte (INTENTIONAL_DEFAULTS)
        cur = d
        parts = c['path'].split('.')
        for p in parts[:-1]:
            cur = cur[next(k for k in cur if k.lower() == p.lower())]
        k = next(k for k in cur if k.lower() == parts[-1].lower())
        assert cur[k] == c['old'], f'{c["path"]}: Standardwert in der PowerShell-Fassung ist nicht mehr {c["old"]!r}'
        cur[k] = c['new']
    for path in INTENTIONAL_REMOVED_DEFAULTS:  # bewusst entfernte Standardwerte
        cur = d
        for p in path[:-1]:
            cur = cur[next(k for k in cur if k.lower() == p.lower())]
        del cur[next(k for k in cur if k.lower() == path[-1].lower())]
    return d


def ps_settings_sections(ps):
    t = (ps / 'lib' / 'Settings.ps1').read_text(encoding='utf-8-sig')
    return ps_literal_after(t, '$script:SettingsSections = ')


def ps_dq_raw(t, i):
    """Rohinhalt einer "…"-Zeichenkette ab t[i] == '"' (ohne Auflösen der Variablen) und Position danach"""
    j = i + 1
    out = []
    while j < len(t):
        if t[j] == '`':
            out.append(t[j + 1])
            j += 2
        elif t[j] == '"':
            if t[j + 1:j + 2] == '"':
                out.append('"')
                j += 2
            else:
                return ''.join(out), j + 1
        elif t[j] == '$' and t[j + 1:j + 2] == '(':
            # $( … ) darf Anführungszeichen enthalten
            k, depth = j + 1, 0
            while k < len(t):
                if t[k] == '(':
                    depth += 1
                elif t[k] == ')':
                    depth -= 1
                    if depth == 0:
                        break
                k += 1
            out.append(t[j:k + 1])
            j = k + 1
        else:
            out.append(t[j])
            j += 1
    raise PsParseError('Zeichenkette ohne Ende')


def ps_sq_raw(t, i):
    j = i + 1
    out = []
    while True:
        k = t.index("'", j)
        out.append(t[j:k])
        if t[k + 1:k + 2] == "'":
            out.append("'")
            j = k + 2
        else:
            return ''.join(out), k + 1


def ps_paren_expr(t, i):
    """Ausdruck in Klammern ab t[i] == '(' bis zur passenden Klammer (Zeichenketten beachtet)"""
    depth, j = 0, i
    while j < len(t):
        c = t[j]
        if c == "'":
            _, j = ps_sq_raw(t, j)
            continue
        if c == '"':
            _, j = ps_dq_raw(t, j)
            continue
        if c == '(':
            depth += 1
        elif c == ')':
            depth -= 1
            if depth == 0:
                return t[i:j + 1], j + 1
        j += 1
    raise PsParseError('Klammer ohne Ende')


def ps_expr_strings(expr):
    """Zeichenketten-Token eines Ausdrucks: [('sq'|'dq', Inhalt)]"""
    out = []
    j = 0
    while j < len(expr):
        if expr[j] == "'":
            v, j = ps_sq_raw(expr, j)
            out.append(('sq', v))
        elif expr[j] == '"':
            v, j = ps_dq_raw(expr, j)
            out.append(('dq', v))
        else:
            j += 1
    return out


def split_ps_vars(s):
    return re.split(r'\$\([^)]*\)|\$\{[^}]*\}|\$[A-Za-z_][A-Za-z0-9_:]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*(?:\[[^\]]*\])?', s)


def ps_messages(ps):
    """Stop-Api-Aufrufe: (Datei, Status, Textteile, Code, vollständig_literal)"""
    files = sorted((ps / 'lib').glob('*.ps1')) + [ps / 'Start-Bibliothek.ps1']
    out = []
    call = re.compile(r"Stop-Api\s+(\d{3})\s+")
    for f in files:
        if not f.exists():
            continue
        t = f.read_text(encoding='utf-8-sig')
        for m in call.finditer(t):
            p = PsLit(t, m.end())
            c = t[p.i]
            try:
                if c == "'":
                    msg = p.sq()
                    parts, literal = [msg], True
                elif c == '"':
                    content, end = ps_dq_raw(t, p.i)
                    p.i = end
                    parts = split_ps_vars(content)
                    literal = False
                elif c == '(':
                    expr, end = ps_paren_expr(t, p.i)
                    p.i = end
                    parts = []
                    for kind, content in ps_expr_strings(expr):
                        if kind == 'sq':
                            parts.extend(re.split(r'\{\d+(?::[^}]*)?\}', content))
                        else:
                            for x in split_ps_vars(content):
                                parts.extend(re.split(r'\{\d+(?::[^}]*)?\}', x))
                    literal = False
                else:
                    continue  # Variable als Text – nicht prüfbar
            except (IndexError, PsParseError):
                continue
            p.skip(newlines=False)
            code = ''
            if p.i < len(t) and t[p.i] == "'":
                code = p.sq()
            line = t.count('\n', 0, m.start()) + 1
            out.append({'file': f.name, 'line': line, 'status': int(m.group(1)), 'parts': [x for x in parts if x.strip()], 'code': code, 'literal': literal})
    return out


def js_scan_expr(t, i, stop=',);'):
    """Ausdruck ab Position i bis zu einem Trennzeichen auf oberster Ebene; liefert (Ausdruck, Ende)"""
    depth, j = 0, i
    while j < len(t):
        c = t[j]
        if c in "'\"":
            k = j + 1
            while t[k] != c:
                k += 2 if t[k] == '\\' else 1
            j = k + 1
            continue
        if c == '`':
            k = j + 1
            while t[k] != '`':
                if t[k] == '\\':
                    k += 2
                    continue
                if t.startswith('${', k):
                    _, k = js_scan_expr(t, k + 2, '}')
                    k += 1
                    continue
                k += 1
            j = k + 1
            continue
        if c in '([{':
            depth += 1
        elif c in ')]}':
            if depth == 0:
                if c in stop:
                    return t[i:j], j
            else:
                depth -= 1
        elif depth == 0 and c in stop:
            return t[i:j], j
        elif c == '\n' and depth == 0 and ';' in stop:
            return t[i:j], j
        j += 1
    return t[i:], j


def js_split_plus(e):
    """Ausdruck an + der obersten Ebene teilen"""
    parts, depth, j, start = [], 0, 0, 0
    while j < len(e):
        c = e[j]
        if c in "'\"`":
            k = j + 1
            while k < len(e) and e[k] != c:
                k += 2 if e[k] == '\\' else 1
            j = k + 1
            continue
        if c in '([{':
            depth += 1
        elif c in ')]}':
            depth -= 1
        elif c == '+' and depth == 0:
            parts.append(e[start:j].strip())
            start = j + 1
        j += 1
    parts.append(e[start:].strip())
    return [p for p in parts if p]


PH = '\x01'


def js_path_pattern(e):
    """Pfadausdruck → Pfad mit Platzhaltern (\x01 = beliebiges Segment); Abfrageteile entfallen"""
    out = ''
    for term in js_split_plus(e.strip()):
        if '?' in out:
            break
        m = re.fullmatch(r'(?:\w+\.)?P\((.*)\)', term, re.S)
        if m:
            first, _ = js_scan_expr(m.group(1), 0, ',')
            out += js_path_pattern(first)
            continue
        if re.fullmatch(r"'[^']*'|\"[^\"]*\"", term):
            out += term[1:-1]
        elif term.startswith('`') and term.endswith('`'):
            out += re.sub(r'\$\{(?:[^{}]|\{[^{}]*\})*\}', PH, term[1:-1])
        elif re.search(r"['\"`]\?|qs\(", term):
            out += '?'
        else:
            out += PH
    return out.split('?')[0]


def frontend_calls(ps_or_rs):
    # app.js und meta-manager.js (Oberfläche des Metadaten-Managers, aus app.js ausgelagert)
    t = '\n'.join(f.read_text(encoding='utf-8') for f in sorted((ps_or_rs / 'www').glob('*.js')))
    calls, seen_pos = [], set()
    for m in re.finditer(r"\bapi\(", t):
        meth_expr, k = js_scan_expr(t, m.end())
        if k >= len(t) or t[k] != ',':
            continue
        mm = re.fullmatch(r"\s*'([A-Z]+)'\s*", meth_expr)
        path_expr, _ = js_scan_expr(t, k + 1)
        if '/api/' not in path_expr:
            continue
        # Bedingte Pfade (a ? '/api/x' : '/api/y'): jede Möglichkeit einzeln
        alts = re.findall(r"'(/api/[^']*)'", path_expr) if re.search(r"\?\s*'/api/", path_expr) else [None]
        for alt in alts:
            pat = alt if alt else js_path_pattern(path_expr)
            calls.append({'method': mm.group(1) if mm else None, 'expr': path_expr.strip()[:90], 'pattern': pat})
        for q in re.finditer(r"['`]/api/", path_expr):
            seen_pos.add(k + 1 + q.start())
    # Weitere Pfade (Links, Bilder, Downloads)
    for q in re.finditer(r"['`]/api/", t):
        if any(abs(q.start() - p) < 3 for p in seen_pos):
            continue
        e, _ = js_scan_expr(t, q.start(), ',);:')
        calls.append({'method': None, 'expr': e.strip()[:90], 'pattern': js_path_pattern(e)})
    return calls


# ---------------------------------------------------------------------------------------------------------------------
# Beispielpfade zu Routenmustern
# ---------------------------------------------------------------------------------------------------------------------

CANDIDATES = ['INV-0000001', '1', 'GR-0001', '0123456789abcdef0123456789abcdef', '01234567-89ab-cdef-0123-456789abcdef', 'testkonto', 'bibliothek-20261201-020000', 'bibliothek-schule-a-20261201-020000',
              'de', 'abc', 'x1', 'isbn', '9783161484100', 'schule-a', 'k1', 'buch', 'a']


def py_rx(p):
    return p.replace('(?<', '(?P<')


def named_groups(p):
    """[(name, teilmuster, start, ende)] der benannten Gruppen (oberste Ebene)"""
    out = []
    i = 0
    while True:
        i = p.find('(?<', i)
        if i < 0:
            return out
        name = p[i + 3:p.index('>', i)]
        depth, j = 0, i
        while j < len(p):
            if p[j] == '\\':
                j += 2
                continue
            if p[j] == '(':
                depth += 1
            elif p[j] == ')':
                depth -= 1
                if depth == 0:
                    break
            j += 1
        out.append((name, p[p.index('>', i) + 1:j], i, j + 1))
        i = j + 1


def sample_path(p):
    s = p
    for name, sub, a, b in reversed(named_groups(p)):
        val = next((c for c in CANDIDATES if re.fullmatch(py_rx(sub), c)), None)
        if val is None and re.fullmatch(r'[a-z0-9-]+(\|[a-z0-9-]+)+', sub):
            val = sub.split('|')[0]
        if val is None:
            raise SystemExit(f'Kein Beispielwert für Gruppe {name} ({sub}) in {p}')
        s = s[:a] + val + s[b:]
    s = s.replace('\\.', '.').replace('\\-', '-')
    if not re.fullmatch(py_rx(p), s):
        raise SystemExit(f'Beispielpfad passt nicht: {s} ↔ {p}')
    return s


def first_match(routes, method, path):
    known = False
    for r in routes:
        if re.fullmatch(py_rx(r['path']), path):
            known = True
            if r['method'] == method:
                return r, True
    return None, known


# ---------------------------------------------------------------------------------------------------------------------
# Prüfungen
# ---------------------------------------------------------------------------------------------------------------------

# ---------------------------------------------------------------------------------------------------------------------
# Bewusste Abweichungen von „1:1“ (auf Wunsch des Nutzers, Dezember 2026)
#
# Texte, die die alten PowerShell-Skripte und -Schalter nennen, nennen in der Rust-Fassung die neuen Befehle (Tabelle
# „Rust-Version und Umstieg von PowerShell“ im README). Jeder Eintrag: Bereich, Datei der PowerShell-Fassung, Datei der
# Rust-Fassung, alter Text (wörtlich aus der PowerShell-Quelle), neuer Text (wörtlich aus der Rust-Quelle), sichtbar über
# die Schnittstelle (api=True: muss dann auch in tools/api_compare_scenario.json unter expectedDifferences stehen).
# Bereiche: messages = Stop-Api-Fehlertext, settings-help = Hilfetext eines Feldes der Einstellungen (path = Feld),
# text = sonstiger Text der Schnittstelle, cli = Meldung der Kommandozeile.
# ---------------------------------------------------------------------------------------------------------------------

# Bewusst geänderte Standardwerte (Pfad in der Konfiguration, alter Wert der PowerShell-Fassung, neuer Wert, Beschriftung der Auswahl)
INTENTIONAL_DEFAULTS = [
    {'path': 'Library.Metadata.Covers.OpenLibrarySize', 'old': 'M', 'new': 'L',
     'what': 'Open Library liefert Titelbilder in Größe M nur mit rund 180 Pixel Breite; sie wirkten beim Stöbern verpixelt (Issue #7)',
     'labels': {'M': ('mittel (Vorgabe)', 'mittel'), 'L': ('groß', 'groß (Vorgabe)')}},
]

# Bewusst entfernt: die Brave-Bildersuche
INTENTIONAL_REMOVED_DEFAULTS = [
    ('Library', 'Metadata', 'Images', 'Brave'),
    ('Library', 'Metadata', 'HostDelaysMs', 'api.search.brave.com'),
]
INTENTIONAL_REMOVED_FIELDS = ('Library.Metadata.Images.Brave.',)
INTENTIONAL_REMOVED_OPTIONS = {'Library.Metadata.Images.Providers': ('brave',)}
INTENTIONAL_NOTES = {'Google und Brave brauchen einen eigenen Zugang (API-Schlüssel) und sind standardmäßig aus.':
                     'Die Google-Bildersuche braucht einen eigenen Zugang (API-Schlüssel) und ist standardmäßig aus.'}

INTENTIONAL_CHANGES = [
    {'area': 'text', 'ps': 'lib/Setup.ps1', 'rs': 'src/auth/setup.rs', 'api': True,
     'what': 'Anmeldung mit abgelaufenem Einrichtungskonto (Access.Denied)',
     'old': 'Ein neues Einmalkennwort vergibt die Serveradministration mit „Start-Bibliothek.ps1 -RenewSetupAccount“ (siehe README).',
     'new': 'Ein neues Einmalkennwort vergibt die Serveradministration mit „sudo sam-admin --renew-setup-account“ (Windows: „Run-Bibliothek.ps1 -RenewSetupAccount“, siehe README).'},
    {'area': 'settings-help', 'ps': 'lib/Settings.ps1', 'rs': 'src/settings.rs', 'api': True, 'path': 'Server.Prefix',
     'what': 'Hilfetext Server.Prefix (sam bindet die Ports selbst, keine URL-Reservierung mehr)',
     'old': 'Eine Adresse je Zeile, z. B. http://127.0.0.1:8080/ (TLS übernimmt nginx). Unter Windows muss für jede Adresse eine URL-Reservierung bestehen.',
     'new': 'Eine Adresse je Zeile, z. B. http://127.0.0.1:8080/ (TLS übernimmt nginx).'},
    {'area': 'messages', 'ps': 'lib/Settings.ps1', 'rs': 'src/settings.rs', 'api': True,
     'what': '409 bei unlesbaren gespeicherten Einstellungen',
     'old': '). Bitte die betroffenen Zeilen in der Tabelle app_settings entfernen (psql: DELETE FROM app_settings WHERE key = ...) oder den Server einmal mit -IgnoreDbSettings starten.',
     'new': '). Bitte die betroffenen Zeilen in der Tabelle app_settings entfernen (psql: DELETE FROM app_settings WHERE key = ...) oder den Server einmal mit sam --ignore-db-settings starten.'},
    {'area': 'text', 'ps': 'lib/Settings.ps1', 'rs': 'src/settings.rs', 'api': True,
     'what': 'Hinweis bei fehlendem Basis-DN/Dienstkonto (install.sh kennt keine AD-Optionen mehr; Active Directory nur in der Weboberfläche)',
     'old': 'Bitte ergänzen (Einstellungen → Active Directory, install.sh --ad-base-dn/--ad-bind-user) oder Auth.Ad.Host leeren',
     'new': 'Bitte ergänzen (Einstellungen → Active Directory) oder Auth.Ad.Host leeren'},
    {'area': 'text', 'ps': 'lib/Rescue.ps1', 'rs': 'src/auth/rescue.rs', 'api': True,
     'what': 'Grund beim Beenden des Notfallzugangs auf dem Server (endedReason in /api/rescue, Protokoll)',
     'old': 'Auf dem Server beendet (-RescueEnd)',
     'new': 'Auf dem Server beendet (--rescue-end)'},
    {'area': 'cli', 'ps': 'lib/Rescue.ps1', 'rs': 'src/auth/rescue.rs', 'api': False,
     'what': 'Kommandozeile: ungültige Dauer des Notfallzugangs',
     'old': '-RescueMinutes muss zwischen ',
     'new': '--rescue-minutes muss zwischen '},
    {'area': 'cli', 'ps': 'lib/Rescue.ps1', 'rs': 'src/auth/rescue.rs', 'api': False,
     'what': 'Kommandozeile: zu langer Grund des Notfallzugangs',
     'old': '-RescueReason ist zu lang (höchstens 500 Zeichen).',
     'new': '--rescue-reason ist zu lang (höchstens 500 Zeichen).'},
]


# Dateien in www/, die bewusst von der PowerShell-Fassung abweichen (Wunsch des Nutzers, siehe PORTING-NOTES.md „Abweichungen von 1:1“)
WWW_INTENTIONAL = {'app.js', 'style.css', 'index.html', 'meta-manager.js'}


def intentional_old(area, ps_file=None):
    """Alte Texte eines Bereichs (optional nur aus einer Datei der PowerShell-Fassung, Vergleich über den Dateinamen)"""
    return [c for c in INTENTIONAL_CHANGES if c['area'] == area and (ps_file is None or Path(c['ps']).name == Path(ps_file).name)]


def changed_part(part, ps_file):
    """Textteil eines Stop-Api-Aufrufs mit bewusster Änderung (für --emit)"""
    for c in intentional_old('messages', ps_file):
        if part.strip() and part.strip() in c['old']:
            return part.replace(part.strip(), c['new'] if part.strip() == c['old'] else part.strip())
    return part


class Report:
    def __init__(self, verbose):
        self.problems = []
        self.verbose = verbose

    def bad(self, area, msg):
        self.problems.append((area, msg))
        print(f'  ✗ [{area}] {msg}')

    def ok(self, area, msg):
        print(f'  ✓ [{area}] {msg}')

    def note(self, area, msg):
        print(f'  ~ [{area}] {msg}')


def deep_diff(a, b, path=''):
    """Unterschiede zweier JSON-artiger Werte (Schlüssel ohne Groß-/Kleinschreibung, 8 == 8.0)"""
    out = []
    if isinstance(a, dict) and isinstance(b, dict):
        bl = {k.lower(): k for k in b}
        for k in a:
            if k.lower() not in bl:
                out.append(f'{path}.{k}: fehlt in Rust')
            else:
                out.extend(deep_diff(a[k], b[bl[k.lower()]], f'{path}.{k}'))
        al = {k.lower() for k in a}
        for k in b:
            if k.lower() not in al:
                out.append(f'{path}.{k}: nur in Rust')
    elif isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            out.append(f'{path}: Länge {len(a)} ↔ {len(b)}')
        for i, (x, y) in enumerate(zip(a, b)):
            out.extend(deep_diff(x, y, f'{path}[{i}]'))
    elif isinstance(a, bool) or isinstance(b, bool):
        if a is not b:
            out.append(f'{path}: {a!r} ↔ {b!r}')
    elif isinstance(a, (int, float)) and isinstance(b, (int, float)):
        if float(a) != float(b):
            out.append(f'{path}: {a!r} ↔ {b!r}')
    elif a != b:
        out.append(f'{path}: {a!r} ↔ {b!r}')
    return out


def check_routes(ps_r, rs_r, rep):
    if len(ps_r) != len(rs_r):
        rep.bad('routes', f'Anzahl {len(ps_r)} (PowerShell) ↔ {len(rs_r)} (Rust)')
    for i, (a, b) in enumerate(zip(ps_r, rs_r), 1):
        for k in ('method', 'path', 'auth', 'handler'):
            if a[k] != b[k]:
                rep.bad('routes', f'#{i} {k}: {a[k]!r} ↔ {b[k]!r}')
    if not [p for p in rep.problems if p[0] == 'routes']:
        rep.ok('routes', f'{len(ps_r)} Routen gleich (Reihenfolge, Methode, Muster, Zugriff, Handler)')


def check_handlers(ps_r, rs, rep):
    disp = (rs / 'src' / 'api' / 'dispatch.rs').read_text(encoding='utf-8')
    src = '\n'.join(f.read_text(encoding='utf-8') for f in (rs / 'src').rglob('*.rs'))
    missing = []
    for h in sorted({r['handler'] for r in ps_r}):
        fn = snake(h)
        if f'"{h}"' not in disp or not re.search(r'\bfn ' + re.escape(fn) + r'\b', src):
            missing.append(f'{h} → {fn}')
    for m in missing:
        rep.bad('handlers', m)
    if not missing:
        rep.ok('handlers', f'{len({r["handler"] for r in ps_r})} Handler mit gleichnamiger Rust-Funktion')


def check_defaults(ps, rs, rep):
    a = ps_defaults(ps)
    b = rust_defaults(rs)
    diffs = deep_diff(a, b, 'Standardwerte')
    for d in diffs:
        rep.bad('defaults', d)
    if not diffs:
        rep.ok('defaults', 'eingebaute Standardwerte gleich')


def check_messages(ps, rs, rep):
    msgs = ps_messages(ps)
    lits = []
    for f in (rs / 'src').rglob('*.rs'):
        lits.extend(rust_string_literals(f.read_text(encoding='utf-8')))
    blob = '\x00'.join(lits)
    # Rust-Formatzeichenketten: {{ und }} stehen für { und }
    blob_fmt = blob.replace('{{', '{').replace('}}', '}')
    missing = 0
    changed = 0
    for m in msgs:
        for part in m['parts']:
            frag = part.strip()
            if len(frag) < 3:
                continue
            if frag not in blob and frag not in blob_fmt:
                # bewusst geändert (INTENTIONAL_CHANGES, Bereich messages): Prüfung des neuen Textes in check_intentional
                if any(frag in c['old'] for c in intentional_old('messages', m['file'])):
                    changed += 1
                    continue
                missing += 1
                rep.bad('messages', f'{m["file"]}:{m["line"]} ({m["status"]}) Text fehlt: {frag!r}')
        if m['code'] and f'"{m["code"]}"' not in '\x00'.join(f'"{x}"' for x in lits):
            missing += 1
            rep.bad('messages', f'{m["file"]}:{m["line"]} Code fehlt: {m["code"]!r}')
    if not missing:
        extra = f' ({changed} Textteil(e) bewusst geändert, siehe „Bewusst geänderte Texte“)' if changed else ''
        rep.ok('messages', f'{len(msgs)} Stop-Api-Aufrufe: alle Texte und Codes in der Rust-Fassung vorhanden{extra}')
    return msgs


def check_intentional(ps, rs, scenario, rep):
    """Bewusst geänderte Texte: alt in der PowerShell-Quelle, neu in den Rust-Literalen, alt dort nicht mehr;
    API-Texte zusätzlich als expectedDifferences im Szenario von tools/api_compare.py"""
    try:
        exp_diffs = json.loads(scenario.read_text(encoding='utf-8')).get('expectedDifferences', [])
    except (OSError, ValueError) as e:
        exp_diffs = []
        rep.bad('changes', f'Szenario {scenario} nicht lesbar: {e}')
    pairs = {(d.get('old'), d.get('new')) for d in exp_diffs}
    bad = 0
    for c in INTENTIONAL_CHANGES:
        where = f'{c["ps"]} → {c["rs"]} ({c["what"]})'
        ps_text = (ps / c['ps']).read_text(encoding='utf-8-sig') if (ps / c['ps']).exists() else ''
        lits = rust_string_literals((rs / c['rs']).read_text(encoding='utf-8')) if (rs / c['rs']).exists() else []
        blob = '\x00'.join(lits)
        errs = []
        if c['old'] not in ps_text:
            errs.append('alter Text fehlt in der PowerShell-Fassung')
        if c['new'] not in blob:
            errs.append('neuer Text fehlt in der Rust-Fassung')
        if c['old'] in blob:
            errs.append('alter Text steht noch in der Rust-Fassung')
        if c['api'] and (c['old'], c['new']) not in pairs:
            errs.append('fehlt in tools/api_compare_scenario.json (expectedDifferences)')
        if errs:
            bad += 1
            rep.bad('changes', f'{where}: ' + '; '.join(errs))
        else:
            rep.note('bewusst geändert', f'{where}\n        alt: {c["old"]}\n        neu: {c["new"]}')
    known = {(c['old'], c['new']) for c in INTENTIONAL_CHANGES}
    for d in exp_diffs:
        if (d.get('old'), d.get('new')) not in known:
            bad += 1
            rep.bad('changes', f'expectedDifferences im Szenario ohne Eintrag in INTENTIONAL_CHANGES: {d.get("old")!r}')
    if not bad:
        rep.ok('changes', f'{len(INTENTIONAL_CHANGES)} bewusst geänderte Texte belegt ({sum(1 for c in INTENTIONAL_CHANGES if c["api"])} davon über die Schnittstelle sichtbar)')


def resolve_frontend(calls, routes, rep):
    """Pfade der Oberfläche auf Routen abbilden: Platzhalter gegen die Beispielpfade der Routen"""
    samples = [(sample_path(r['path']), r) for r in routes]
    out, bad, seen = [], 0, set()
    for c in calls:
        pat = c['pattern']
        rx = re.escape(pat).replace(re.escape(PH), '[^/?]+')
        hits = [(sp, r) for sp, r in samples if re.fullmatch(rx, sp) and (c['method'] is None or r['method'] == c['method'])]
        if not hits and c['method'] is None:
            # unvollständiger Ausdruck (z. B. Pfad am Zeilenende fortgesetzt): Präfix
            hits = [(sp, r) for sp, r in samples if re.match(rx, sp)]
        if not hits:
            bad += 1
            rep.bad('frontend', f'keine Route für {c["method"] or "*"} {pat.replace(PH, "…")}   ({c["expr"]})')
            continue
        sp, r = hits[0]
        key = (c['method'] or r['method'], sp)
        if key not in seen:
            seen.add(key)
            out.append({'method': key[0], 'path': sp, 'route': r['handler'], 'source': pat.replace(PH, '…')})
    if not bad:
        rep.ok('frontend', f'{len(calls)} API-Pfade aus www/*.js treffen eine Route ({len(out)} verschiedene)')
    return out


def expected_settings(ps):
    """Erwartete Felder von GET /api/admin/settings[?page=sources] (Invoke-ApiSettings) bei frischer Datenbank"""
    secs = ps_settings_sections(ps)
    defaults = ps_defaults(ps)

    def at(cfg, path):
        cur = cfg
        for part in path.split('.'):
            if not isinstance(cur, dict):
                return None
            k = next((x for x in cur if x.lower() == part.lower()), None)
            if k is None:
                return None
            cur = cur[k]
        return cur

    pages = {'settings': [], 'sources': []}
    for s in secs:
        page = s.get('Page', 'settings')
        fields = []
        for f in s.get('Fields', []):
            if f.get('Hd') or f['P'].startswith(INTENTIONAL_REMOVED_FIELDS):
                continue
            hlp = f.get('H') or None
            for c in intentional_old('settings-help'):
                if c['path'] == f['P'] and hlp == c['old']:
                    hlp = c['new']  # bewusst geändert (INTENTIONAL_CHANGES)
            o = {'path': f['P'], 'type': f['T'], 'label': f['L'], 'help': hlp, 'restart': bool(f.get('R')), 'readonly': bool(f.get('Ro'))}
            if f['T'] == 'int':
                o['min'] = int(f.get('Min') or 0)
                o['max'] = int(f.get('Max') or 0)
            if f.get('O'):
                o['options'] = [{'value': str(x[0]), 'label': str(x[1])} for x in f['O'] if str(x[0]) not in INTENTIONAL_REMOVED_OPTIONS.get(f['P'], ())]
                for c in INTENTIONAL_DEFAULTS:  # geänderte Beschriftung der Vorgabe
                    if c['path'] == f['P']:
                        for op in o['options']:
                            old_new = c['labels'].get(op['value'])
                            if old_new and op['label'] == old_new[0]:
                                op['label'] = old_new[1]
            v = at(defaults, f['P'])
            if f['T'] == 'secret':
                o['isSet'] = bool(v)
            elif f['T'] in ('list', 'multi'):
                o['value'] = [str(x) if not isinstance(x, bool) else ('True' if x else 'False') for x in (v if isinstance(v, list) else ([] if v is None else [v]))]
            elif f['T'] not in ('adservers',):
                o['value'] = v
            fields.append(o)
        pages[page].append({'id': s['Id'], 'title': s['Title'], 'note': INTENTIONAL_NOTES.get(s.get('Note'), s.get('Note')) or None, 'fields': fields})
    return pages


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--ps-src', required=True, help='Ordner der PowerShell-Fassung (mit lib/, www/, Start-Bibliothek.ps1)')
    ap.add_argument('--rs-src', default=str(Path(__file__).resolve().parent.parent), help='Ordner der Rust-Fassung (Standard: dieses Projekt)')
    ap.add_argument('--emit', action='store_true', help='tests/m8_expected.json aus den PowerShell-Quellen schreiben')
    ap.add_argument('--verbose', action='store_true')
    a = ap.parse_args()
    ps, rs = Path(a.ps_src), Path(a.rs_src)
    rep = Report(a.verbose)

    print('Routen und Handler')
    ps_r, rs_r = ps_routes(ps), rust_routes(rs)
    check_routes(ps_r, rs_r, rep)
    check_handlers(ps_r, rs, rep)
    print('Standardwerte')
    check_defaults(ps, rs, rep)
    print('Fehlertexte (Stop-Api)')
    msgs = check_messages(ps, rs, rep)
    print('Oberfläche (www/*.js)')
    www_diff = sorted(f.name for f in (rs / 'www').iterdir() if f.is_file() and not ((ps / 'www' / f.name).exists() and (ps / 'www' / f.name).read_bytes() == f.read_bytes()))
    www_other = [n for n in www_diff if n not in WWW_INTENTIONAL]
    if not (ps / 'www').exists() or www_other:
        rep.bad('frontend', 'www/ weicht von der PowerShell-Fassung ab: ' + ', '.join(www_other or ['www/ fehlt']))
    elif www_diff:
        rep.ok('frontend', 'www/ Byte für Byte gleich, bis auf bewusst geänderte Dateien: ' + ', '.join(www_diff))
    else:
        rep.ok('frontend', 'www/ Byte für Byte gleich')
    fe = resolve_frontend(frontend_calls(rs), ps_r, rep)
    print('Bewusst geänderte Texte (Abweichung von 1:1 auf Wunsch des Nutzers)')
    check_intentional(ps, rs, rs / 'tools' / 'api_compare_scenario.json', rep)

    if a.emit:
        routes = []
        for r in ps_r:
            sp = sample_path(r['path'])
            first, _ = first_match(ps_r, r['method'], sp)
            used = {x['method'] for x in ps_r if re.fullmatch(py_rx(x['path']), sp)}
            wrong = next((m for m in ('PATCH', 'PUT', 'DELETE', 'POST', 'GET') if m not in used), None)
            routes.append({'method': r['method'], 'path': r['path'], 'auth': r['auth'], 'handler': r['handler'], 'sample': sp,
                           'effective': {'handler': first['handler'], 'auth': first['auth']}, 'wrongMethod': wrong})
        exp = {
            '_hinweis': 'Erzeugt von tools/api_parity.py --emit aus den Quellen der PowerShell-Fassung 19.2.0 – nicht von Hand ändern.',
            'routes': routes,
            'settings': expected_settings(ps),
            'frontend': fe,
            'messages': [{'status': m['status'], 'parts': [changed_part(p, m['file']) for p in m['parts']], 'code': m['code']} for m in msgs if m['literal']],
            'intentionalChanges': [{k: c[k] for k in ('area', 'what', 'old', 'new', 'api')} for c in INTENTIONAL_CHANGES],
        }
        out = rs / 'tests' / 'm8_expected.json'
        out.write_text(json.dumps(exp, ensure_ascii=False, indent=1) + '\n', encoding='utf-8')
        print(f'Erwartungen geschrieben: {out} ({len(routes)} Routen, {sum(len(s["fields"]) for p in exp["settings"].values() for s in p)} Einstellungen, {len(fe)} Aufrufe der Oberfläche)')

    print()
    if rep.problems:
        print(f'{len(rep.problems)} Abweichung(en).')
        return 1
    print('Keine Abweichungen.')
    return 0


if __name__ == '__main__':
    sys.exit(main())
