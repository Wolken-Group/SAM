#!/usr/bin/env python3
"""S.A.M. – Vergleich zweier laufender Server (alte PowerShell-Fassung ↔ neue Rust-Fassung), Meilenstein 8.

Beide Server brauchen eine FRISCHE Datenbank mit offenem Einrichtungskonto (Neuinstallation). Das Werkzeug
1. meldet sich auf beiden mit dem Einmalkennwort an, ändert es und legt dasselbe lokale Schulträger-Konto an,
2. führt den Ablauf aus tools/api_compare_scenario.json Schritt für Schritt auf beiden Servern aus
   (Schritt „sweep“: alle GET-Routen mit den Beispielpfaden aus tests/m8_expected.json),
3. vergleicht Status, Content-Type und Antwort (JSON nach Normalisierung, sonst Text) und schreibt einen Bericht.

Normalisierung: Zeitpunkte (ISO 8601) werden zu "<Zeit>", Zahlen 8 und 8.0 sind gleich, Schlüssel aus ignoreKeys
(Szenario) bzw. --ignore-key werden übergangen, ebenso die Werte der Einstellungen aus environmentSettings (Adresse,
Datenbank – hängen von der Installation ab). Die Reihenfolge der Schlüssel wird nur mit --strict-order verglichen.

Bewusste Abweichungen: Die Rust-Fassung nennt in einigen Texten die neuen Befehle statt der alten Skripte (Liste
expectedDifferences im Szenario, dieselben Einträge wie INTENTIONAL_CHANGES in tools/api_parity.py). In jeder Antwort
der ALTEN Fassung wird dafür jeder Text 'old' vor dem Vergleich durch 'new' ersetzt; betroffene Anfragen sind im
Bericht mit expectedApplied gekennzeichnet. --no-expected-differences schaltet das ab (dann erscheinen sie als Unterschied).

Beispiel (alte Fassung auf Port 8080, neue auf 8081, je eigene Datenbank):
  python3 tools/api_compare.py --old http://127.0.0.1:8080 --old-setup-password 'xxxxx-…' \\
                               --new http://127.0.0.1:8081 --new-setup-password 'yyyyy-…' --report vergleich.json

Die Einmalkennwörter zeigen die Installer bzw. `sam --new-setup-account` (Linux: `sudo sam-admin --new-setup-account`) /
`Start-Bibliothek.ps1 -NewSetupAccount` (alte Fassung).
Nur die Python-Standardbibliothek wird gebraucht (läuft auch unter Windows). Exit-Code 0 = gleich, 1 = Unterschiede.
"""
import argparse
import http.cookiejar
import json
import re
import sys
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
ADMIN_SAM = 'abnahme.admin'
ADMIN_PW = 'Abnahme-Kennwort-2026-xyz'
SETUP_NEW_PW = 'Einrichtung-Kennwort-2026-xyz'


class Server:
    def __init__(self, label, base):
        self.label = label
        self.base = base.rstrip('/')
        self.jar = http.cookiejar.CookieJar()
        self.opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))
        self.csrf = ''
        self.vars = {}

    def request(self, method, path, body=None):
        data = None
        headers = {}
        if method != 'GET':
            data = json.dumps(body if body is not None else {}).encode('utf-8')
            headers['Content-Type'] = 'application/json'
            headers['X-CSRF-Token'] = self.csrf
        req = urllib.request.Request(self.base + path, data=data, method=method, headers=headers)
        try:
            with self.opener.open(req, timeout=60) as r:
                status, ctype, raw = r.status, r.headers.get('Content-Type', ''), r.read()
        except urllib.error.HTTPError as e:
            status, ctype, raw = e.code, e.headers.get('Content-Type', ''), e.read()
        except Exception as e:  # Netzwerkfehler, Zeitüberschreitung
            return {'status': 0, 'ctype': '', 'json': None, 'text': f'Fehler: {e}'}
        text = raw.decode('utf-8', 'replace')
        js = None
        if ctype.startswith('application/json'):
            try:
                js = json.loads(text)
            except ValueError:
                js = None
            if isinstance(js, dict) and isinstance(js.get('csrf'), str):
                self.csrf = js['csrf']
        return {'status': status, 'ctype': ctype, 'json': js, 'text': text}

    def setup(self, setup_pw):
        steps = [
            ('POST', '/api/login', {'username': 'einrichtung', 'password': setup_pw}),
            ('POST', '/api/setup/password', {'current': setup_pw, 'password': SETUP_NEW_PW}),
            ('POST', '/api/admin/accounts', {'sam': ADMIN_SAM, 'displayName': 'Abnahme', 'role': 'admin', 'password': ADMIN_PW, 'mustChange': False}),
            ('POST', '/api/logout', {}),
        ]
        for m, p, b in steps:
            r = self.request(m, p, b)
            if r['status'] != 200:
                raise SystemExit(f'{self.label}: Einrichtung fehlgeschlagen bei {m} {p}: {r["status"]} {r["text"][:300]}')
        self.jar.clear()
        r = self.request('POST', '/api/login', {'username': ADMIN_SAM, 'password': ADMIN_PW})
        if r['status'] != 200:
            raise SystemExit(f'{self.label}: Anmeldung als {ADMIN_SAM} fehlgeschlagen: {r["status"]} {r["text"][:300]}')

    def subst(self, s):
        return re.sub(r'\$\{(\w+)\}', lambda m: str(self.vars.get(m.group(1), m.group(0))), s)


TS = re.compile(r'^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:?\d{2})?$')


ENV_SETTINGS = set()
EXPECTED_DIFFS = []  # (alt, neu): bewusst geänderte Texte, angewendet auf Antworten der alten Fassung


def apply_expected(v, hits):
    """Bewusst geänderte Texte in einer Antwort der alten Fassung durch den neuen Text ersetzen (hits zählt Ersetzungen)"""
    if isinstance(v, dict):
        return {k: apply_expected(x, hits) for k, x in v.items()}
    if isinstance(v, list):
        return [apply_expected(x, hits) for x in v]
    if isinstance(v, str):
        for o, n in EXPECTED_DIFFS:
            if o in v:
                v = v.replace(o, n)
                hits.append(o)
    return v


def normalize(v, ignore):
    if isinstance(v, dict):
        # Einstellungen, die von der Umgebung abhängen (Adresse, Datenbank): Wert übergehen
        drop = {'value', 'source'} if isinstance(v.get('path'), str) and v['path'] in ENV_SETTINGS else set()
        return {k: normalize(x, ignore) for k, x in v.items() if k not in ignore and k not in drop}
    if isinstance(v, list):
        return [normalize(x, ignore) for x in v]
    if isinstance(v, str) and TS.match(v):
        return '<Zeit>'
    if isinstance(v, float) and v.is_integer():
        return int(v)
    return v


def diff(a, b, path='$', strict_order=False, out=None):
    out = [] if out is None else out
    if isinstance(a, dict) and isinstance(b, dict):
        for k in a:
            if k not in b:
                out.append(f'{path}.{k}: nur alt = {short(a[k])}')
        for k in b:
            if k not in a:
                out.append(f'{path}.{k}: nur neu = {short(b[k])}')
        for k in a:
            if k in b:
                diff(a[k], b[k], f'{path}.{k}', strict_order, out)
        if strict_order and [k for k in a if k in b] != [k for k in b if k in a]:
            out.append(f'{path}: andere Reihenfolge der Schlüssel')
    elif isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            out.append(f'{path}: {len(a)} ↔ {len(b)} Einträge')
        for i, (x, y) in enumerate(zip(a, b)):
            diff(x, y, f'{path}[{i}]', strict_order, out)
    elif type(a) is not type(b) and not (isinstance(a, (int, float)) and isinstance(b, (int, float)) and not isinstance(a, bool) and not isinstance(b, bool)):
        out.append(f'{path}: {short(a)} ↔ {short(b)} (Typ)')
    elif a != b:
        out.append(f'{path}: {short(a)} ↔ {short(b)}')
    return out


def short(v):
    s = json.dumps(v, ensure_ascii=False)
    return s if len(s) <= 120 else s[:117] + '…'


def get_path(js, path):
    cur = js
    for part in path.split('.'):
        if isinstance(cur, list):
            cur = cur[int(part)] if part.isdigit() and int(part) < len(cur) else None
        elif isinstance(cur, dict):
            cur = cur.get(part)
        else:
            return None
    return cur


def compare_step(name, method, path, body, old, new, ignore, strict_order, save=None):
    ro = old.request(method, old.subst(path), body)
    rn = new.request(method, new.subst(path), body)
    problems = []
    hits = []
    ro_json = apply_expected(ro['json'], hits)
    ro_text = apply_expected(ro['text'], hits)
    if ro['status'] != rn['status']:
        problems.append(f'Status {ro["status"]} ↔ {rn["status"]}')
    if ro['ctype'] != rn['ctype']:
        problems.append(f'Content-Type {ro["ctype"]!r} ↔ {rn["ctype"]!r}')
    if ro_json is not None or rn['json'] is not None:
        problems.extend(diff(normalize(ro_json, ignore), normalize(rn['json'], ignore), strict_order=strict_order))
    elif ro_text != rn['text']:
        problems.append(f'Text unterschiedlich ({len(ro_text)} ↔ {len(rn["text"])} Zeichen)')
    for var, p in (save or {}).items():
        old.vars[var] = get_path(ro['json'], p)
        new.vars[var] = get_path(rn['json'], p)
    return {'name': name, 'method': method, 'path': path, 'statusOld': ro['status'], 'statusNew': rn['status'], 'equal': not problems, 'problems': problems[:50],
            'expectedApplied': len(hits)}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--old', required=True, help='Adresse der alten Fassung, z. B. http://127.0.0.1:8080')
    ap.add_argument('--new', required=True, help='Adresse der neuen Fassung, z. B. http://127.0.0.1:8081')
    ap.add_argument('--old-setup-password', required=True, help='Einmalkennwort des Einrichtungskontos (alte Fassung)')
    ap.add_argument('--new-setup-password', required=True, help='Einmalkennwort des Einrichtungskontos (neue Fassung)')
    ap.add_argument('--scenario', default=str(HERE / 'api_compare_scenario.json'))
    ap.add_argument('--expected', default=str(HERE.parent / 'tests' / 'm8_expected.json'), help='Beispielpfade für den Schritt „sweep“')
    ap.add_argument('--ignore-key', action='append', default=[], help='weiteren Schlüssel übergehen (mehrfach möglich)')
    ap.add_argument('--strict-order', action='store_true', help='auch die Reihenfolge der Schlüssel vergleichen')
    ap.add_argument('--report', help='Bericht als JSON-Datei schreiben')
    ap.add_argument('--no-expected-differences', action='store_true', help='bewusst geänderte Texte (expectedDifferences im Szenario) nicht angleichen')
    a = ap.parse_args()

    scen = json.loads(Path(a.scenario).read_text(encoding='utf-8'))
    ignore = set(scen.get('ignoreKeys', [])) | set(a.ignore_key)
    ENV_SETTINGS.update(scen.get('environmentSettings', []))
    if not a.no_expected_differences:
        EXPECTED_DIFFS.extend((d['old'], d['new']) for d in scen.get('expectedDifferences', []))
    old, new = Server('alt', a.old), Server('neu', a.new)
    old.setup(a.old_setup_password)
    new.setup(a.new_setup_password)

    results = []
    for st in scen['steps']:
        if st.get('sweep') == 'GET':
            exp = json.loads(Path(a.expected).read_text(encoding='utf-8'))
            for r in exp['routes']:
                if r['method'] != 'GET' or r['effective']['auth'] == 'none':
                    continue
                results.append(compare_step(f'{st["name"]}: {r["handler"]}', 'GET', r['sample'], None, old, new, ignore, a.strict_order))
                print(('  =' if results[-1]['equal'] else '  ≠'), 'GET', r['sample'])
            continue
        res = compare_step(st['name'], st['method'], st['path'], st.get('body'), old, new, ignore, a.strict_order, st.get('save'))
        results.append(res)
        print(('=' if res['equal'] else '≠'), st['method'], st['path'], '–', st['name'])
        for p in res['problems'][:8]:
            print('     ', p)

    bad = [r for r in results if not r['equal']]
    print()
    print(f'{len(results)} Anfragen verglichen, {len(results) - len(bad)} gleich, {len(bad)} unterschiedlich.')
    applied = [r for r in results if r['expectedApplied']]
    if applied:
        print(f'Davon {len(applied)} mit bewusst geändertem Text angeglichen (expectedDifferences): ' + ', '.join(r['name'] for r in applied))
    if a.report:
        Path(a.report).write_text(json.dumps({'old': a.old, 'new': a.new, 'ignoreKeys': sorted(ignore), 'expectedDifferences': [{'old': o, 'new': n} for o, n in EXPECTED_DIFFS], 'results': results}, ensure_ascii=False, indent=1), encoding='utf-8')
        print(f'Bericht: {a.report}')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
