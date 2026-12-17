'use strict';
/* S.A.M. (Schul-Ausleih- und Medienverwaltung) – Single-Page-Oberfläche (ohne Frameworks, ohne externe Ressourcen).
   Alle Texte werden per textContent/Text-Knoten gesetzt (kein innerHTML) -> kein XSS über Medientitel o. Ä. */
(() => {
  const TYPES = { book: 'Buch', magazine: 'Zeitschrift', cd: 'CD', tablet: 'Tablet', equipment: 'Arbeitsmittel' };
  const TYPES_PL = { book: 'Bücher', magazine: 'Zeitschriften', cd: 'CDs', tablet: 'Tablets', equipment: 'Arbeitsmittel' };
  const TYPE_ICON = { book: '📕', magazine: '📰', cd: '💿', tablet: '📱', equipment: '🧰' };
  const CREATOR_LABEL = { book: 'Autor', magazine: 'Herausgeber', cd: 'Interpret', tablet: 'Hersteller', equipment: 'Hersteller' };
  const MEDIA_TYPES = ['book', 'magazine', 'cd']; // Medien mit bibliografischen Daten (Katalogisierung, Stöbern); alle anderen Grundarten sind Geräte
  // Die Grundarten (vom Schulträger gepflegt) kommen vom Server (/api/me, /api/kinds). Die Tabellen oben sind nur der Rückfall
  // für die Zeit vor der Anmeldung; applyKinds ersetzt ihren Inhalt, ohne die Objekte auszutauschen (alle Aufrufer behalten ihre Verweise).
  function applyKinds(list) {
    if (!Array.isArray(list) || !list.length) return;
    for (const o of [TYPES, TYPES_PL, TYPE_ICON, CREATOR_LABEL]) for (const k of Object.keys(o)) delete o[k];
    for (const k of list) { TYPES[k.key] = k.label; TYPES_PL[k.key] = k.labelPl; TYPE_ICON[k.key] = k.icon; CREATOR_LABEL[k.key] = k.creatorLabel; }
  }
  async function refreshKinds() {
    const r = await api('GET', '/api/kinds');
    if (state.me) state.me.kinds = r.kinds;
    applyKinds(r.kinds);
    return r;
  }
  const typeOptions = (allLabel) => [['', allLabel], ...Object.entries(TYPES_PL)];
  // Grundarten „nur Schulträger“ (z. B. Tablets aus dem Excel-Import): Schulen legen keine neuen Medien dieser Art an
  const kindInfo = (key) => ((state.me && state.me.kinds) || []).find((k) => k.key === key) || null;
  const creatableKinds = (keep) => Object.entries(TYPES).filter(([k]) => isAdmin() || k === keep || !(kindInfo(k) || {}).carrierOnly);
  const STATUS = { active: 'aktiv', defect: 'defekt', retired: 'ausgesondert', lost: 'verloren' };
  const state = { me: null, seq: 0 };
  // Erscheinungsbild: Der Name der Software ist „S.A.M.“ (Schul-Ausleih- und Medienverwaltung; bis 16.1 „LeihMa“). Titel und Untertitel des Schulträgers kommen vor der Anmeldung
  // vom Server (Branding.* in der Konfiguration), Farbe und Logo der Schule nach der Anmeldung (state.me.school).
  const BRAND = { product: 'S.A.M.', productLong: 'Schul-Ausleih- und Medienverwaltung', title: 'S.A.M.', subtitle: '', logo: false, version: '' };
  const applyBrand = (page) => { document.title = page ? `${page} – ${BRAND.product}` : BRAND.product + (BRAND.subtitle ? ' – ' + BRAND.subtitle : ''); };
  // Bildmarke: ein hinterlegtes Logo des Schulträgers (Branding.LogoFile) hat Vorrang vor dem S.A.M.-Zeichen
  const brandMark = (cls) => h('img', { class: 'brand-mark' + (cls ? ' ' + cls : '') + (BRAND.logo ? ' logo-custom' : ''), src: BRAND.logo ? '/brand-logo' : '/brand-mark.svg', alt: '' });
  // Wortmarke „S.A.M.“: S in Havelblau, A in Altstadtgrün, M in Stadttor-Rot, die Punkte in Sonnengelb (Farben siehe style.css: .wm-*)
  const wordmark = (cls) => h('span', { class: 'wordmark' + (cls ? ' ' + cls : ''), 'aria-label': BRAND.product },
    [['S', 'wm-1'], ['.', 'wm-dot'], ['A', 'wm-2'], ['.', 'wm-dot'], ['M', 'wm-4'], ['.', 'wm-dot']].map(([ch, c]) => h('span', { class: c, 'aria-hidden': 'true' }, ch)));
  // Erscheinungsbild der Schule: Akzentfarbe als CSS-Variable (CSSOM, mit der Inhaltsrichtlinie vereinbar), Logo über /api/tenants/<id>/logo
  const HEX = /^#[0-9a-f]{6}$/i;
  function inkFor(hex) { // Schriftfarbe auf der Schulfarbe: dunkel auf hellen, weiß auf dunklen Farben (relative Leuchtdichte nach WCAG)
    const ch = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    const lum = 0.2126 * ch[0] + 0.7152 * ch[1] + 0.0722 * ch[2];
    return lum > 0.36 ? '#14202f' : '#ffffff';
  }
  function applySchoolTheme(school) {
    applyAgeTheme();
    const st = document.documentElement.style;
    const c = school && HEX.test(school.color || '') ? school.color : '';
    if (c) { st.setProperty('--school', c); st.setProperty('--school-ink', inkFor(c)); } else { st.removeProperty('--school'); st.removeProperty('--school-ink'); }
  }
  // Altersgerechte Darstellung (ab 16.1): Die Schule legt fest, welche Altersstufen sie hat. Ohne Festlegung gilt die Standarddarstellung.
  // Hat eine Schule mehrere Stufen, wählt jede Person ihre Darstellung im Stöbern (der Browser merkt sie sich je Schule).
  const AGE_GROUPS = [
    { key: 'gs', label: 'Grundschule', short: 'Grundschule', grades: 'Klasse 1–6', icon: '🧸' },
    { key: 'os', label: 'Oberschule (Sekundarstufe I)', short: 'Oberschule', grades: 'Klasse 7–10', icon: '🎒' },
    { key: 'gy', label: 'Gymnasiale Oberstufe (Sekundarstufe II)', short: 'Oberstufe', grades: 'Klasse 11–13', icon: '🎓' },
  ];
  const ageGroupsOf = (school) => (school && Array.isArray(school.ageGroups) ? AGE_GROUPS.filter((g) => school.ageGroups.includes(g.key)) : []);
  const AGE_STORE = 'leihma.age.'; // technischer Schlüssel aus Version 16.1 – bleibt, damit gespeicherte Auswahlen erhalten bleiben
  function currentAge() {
    const school = state.me && state.me.school;
    const groups = ageGroupsOf(school);
    if (!groups.length) return '';
    let saved = '';
    try { saved = localStorage.getItem(AGE_STORE + school.id) || ''; } catch { /* Speicher nicht verfügbar */ }
    return groups.some((g) => g.key === saved) ? saved : groups[0].key;
  }
  function setAge(key) {
    const school = state.me && state.me.school;
    if (school) { try { localStorage.setItem(AGE_STORE + school.id, key); } catch { /* Speicher nicht verfügbar */ } }
    applyAgeTheme();
  }
  function applyAgeTheme() {
    const a = state.me ? currentAge() : '';
    const root = document.documentElement;
    if (a) root.dataset.age = a; else delete root.dataset.age;
    if (state.me && isLearner()) root.dataset.learner = ''; else delete root.dataset.learner;
  }
  const schoolLogo = (school, cls) => (school && school.logo
    ? h('img', { class: 'school-logo' + (cls ? ' ' + cls : ''), src: `/api/tenants/${encodeURIComponent(school.id)}/logo?v=${encodeURIComponent(school.logo)}`, alt: '' })
    : null);
  const COPYRIGHT = '© 2026 Phillip Steffenhagen / bit-Systemberatung';
  // Fußzeile: Urheberzeile und Programmversion (kommt mit dem Erscheinungsbild vom Server, Datei VERSION)
  const siteFooter = () => h('footer', { class: 'site-footer' },
    h('span', { class: 'site-copy' }, COPYRIGHT),
    BRAND.version ? h('span', { class: 'site-version', title: 'Programmversion' }, ' · Version ' + BRAND.version) : null);
  const $app = document.getElementById('app');
  const $toasts = document.getElementById('toasts');

  // ------------------------------------------------------------------ DOM-Helfer
  const LATE_PROPS = new Set(['value']);
  const PROPS = new Set(['checked', 'disabled', 'selected', 'readOnly', 'required', 'hidden', 'multiple']);
  function h(tag, props, ...kids) {
    const el = document.createElement(tag);
    let late = null;
    if (props) {
      for (const [k, v] of Object.entries(props)) {
        if (v === undefined || v === null) continue;
        if (k === 'class') el.className = v;
        else if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2), v);
        else if (k === 'style' && typeof v === 'string') el.style.cssText = v; // CSP (style-src 'self'): kein style-Attribut, aber CSSOM erlaubt
        else if (LATE_PROPS.has(k)) late = { k, v };
        else if (PROPS.has(k)) el[k] = v;
        else if (v === false) continue;
        else el.setAttribute(k, v === true ? '' : String(v));
      }
    }
    add(el, kids);
    if (late) el[late.k] = late.v;
    return el;
  }
  function add(el, kids) {
    for (const k of kids.flat(Infinity)) {
      if (k === null || k === undefined || k === false) continue;
      el.append(k instanceof Node ? k : document.createTextNode(String(k)));
    }
  }
  const clear = (el) => el.replaceChildren();
  // Inhalt ersetzen; null/undefined/false werden wie bei h() übersprungen (replaceChildren würde sonst den Text „null“ einfügen)
  const fill = (el, ...kids) => { el.replaceChildren(); add(el, kids); return el; };
  const debounce = (fn, ms) => { let t; return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); }; };

  function fmtDate(s) { if (!s) return ''; const [y, m, d] = String(s).slice(0, 10).split('-'); return `${d}.${m}.${y}`; }
  function fmtDateTime(s) { if (!s) return ''; return new Date(s).toLocaleString('de-DE', { dateStyle: 'short', timeStyle: 'short' }); }
  function todayIso() { const d = new Date(); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`; }

  function toast(msg, isErr) {
    const t = h('div', { class: 'toast' + (isErr ? ' err' : '') }, msg);
    $toasts.append(t);
    setTimeout(() => t.remove(), isErr || String(msg).length > 90 ? 8000 : 3500);
  }

  function select(options, value, onChange, attrs) {
    return h('select', Object.assign({ onchange: (e) => onChange && onChange(e.target.value), value }, attrs || {}),
      options.map(([v, label]) => h('option', { value: v }, label)));
  }

  function field(label, input, hint, cls) {
    const id = 'f' + (++state.seq);
    input.id = id;
    return h('div', { class: 'field' + (cls ? ' ' + cls : '') }, h('label', { for: id }, label), input, hint ? h('div', { class: 'hint' }, hint) : null);
  }

  function badge(text, kind) { return h('span', { class: 'badge' + (kind ? ' ' + kind : '') }, text); }
  function typeBadge(t) { return badge(TYPES[t] || t); }
  function statusBadge(it) {
    if (it.status && it.status !== 'active') return badge(STATUS[it.status] || it.status, 'bad');
    if (it.loaned) return (it.overdue ?? (it.dueDate && it.dueDate < todayIso())) ? badge('überfällig seit ' + fmtDate(it.dueDate), 'bad') : badge('ausgeliehen bis ' + fmtDate(it.dueDate), 'warn');
    if (it.loanable === false) return badge('nicht ausleihbar');
    return badge('verfügbar', 'ok');
  }
  const emptyBox = (t) => h('div', { class: 'empty' }, t);
  const errorBox = (e) => h('div', { class: 'card form-error' }, e.message || String(e));

  // Cover: nur Bilder vom eigenen Server (/api/images/ID, wegen CSP); ohne Bild ein Platzhalter mit Symbol der Grundart.
  function coverImg(coverId, type, cls) {
    const c = 'cover ' + (cls || ''); // alle Titelbilder haben dasselbe Format (2:3), auch CDs
    const ph = () => h('span', { class: c + ' ph', 'aria-hidden': 'true' }, TYPE_ICON[type] || '📄');
    if (!coverId) return ph();
    const img = h('img', { class: c, src: '/api/images/' + encodeURIComponent(coverId), loading: 'lazy', decoding: 'async', alt: '' });
    img.addEventListener('error', () => img.replaceWith(ph()), { once: true });
    return img;
  }
  const joinNice = (a) => a.filter(Boolean).join(' · ');

  // ------------------------------------------------------------------ API
  async function api(method, path, body) {
    const opts = { method, credentials: 'same-origin', headers: {} };
    if (method !== 'GET') {
      opts.headers['Content-Type'] = 'application/json';
      if (state.me && state.me.csrf) opts.headers['X-CSRF-Token'] = state.me.csrf;
      opts.body = JSON.stringify(body || {});
    }
    let res;
    try { res = await fetch(path, opts); } catch { throw new Error('Keine Verbindung zum Server.'); }
    const text = await res.text();
    let data = null;
    if (text) { try { data = JSON.parse(text); } catch { /* keine JSON-Antwort */ } }
    if (!res.ok) {
      const err = new Error((data && data.error) || `Fehler ${res.status}`);
      err.status = res.status; err.code = data && data.code;
      if (res.status === 401 && state.me && path !== '/api/login') {
        showLogin(state.me.guest ? 'Stöbern ohne Anmeldung ist von hier aus gerade nicht möglich. Bitte melden Sie sich an.' : (err.message || 'Ihre Sitzung ist abgelaufen. Bitte melden Sie sich erneut an.'));
      }
      // Temporäres Einrichtungskonto: erst das Einmalkennwort ändern
      if (res.status === 403 && err.code === 'setup_password' && state.me) showSetupPassword();
      // Lokales Konto (ab 18.0): Kennwortwechsel steht noch aus
      if (res.status === 403 && err.code === 'local_password' && state.me) showSetupPassword('local');
      throw err;
    }
    return data;
  }
  const qs = (o) => new URLSearchParams(Object.fromEntries(Object.entries(o).filter(([, v]) => v !== '' && v !== undefined && v !== null))).toString();
  const groupBadge = (name) => (name ? badge('Gruppe: ' + name) : null);
  // Auswahllisten (klein, deshalb bei Bedarf frisch geladen). tenant = Schule des Mediums (nur für den Schulträger nötig).
  async function loadCategories(tenant) { return (await api('GET', '/api/categories' + (tenant ? '?' + qs({ tenant }) : ''))).categories; }
  async function loadGroups(tenant, q) { return (await api('GET', '/api/groups?' + qs({ tenant, q }))).groups; }
  const uniqueNames = (cats, type) => [...new Set(cats.filter((c) => !type || !c.itemType || c.itemType === type).map((c) => c.name))];
  // Schule, in der neue Einträge angelegt werden (Schulträger: die oben gewählte Schule)
  const writeTenant = () => (state.me.role === 'admin' ? (state.me.actingTenant && state.me.actingTenant !== 'all' ? state.me.actingTenant : '') : state.me.tenantId);

  // ------------------------------------------------------------------ Dialoge
  function modal({ title, body, actions = [], wide = false, onClose }) {
    const dlg = h('dialog', { class: 'modal' + (wide ? ' wide' : '') });
    const err = h('div', { class: 'form-error', role: 'alert' });
    const close = () => { try { dlg.close(); } catch { /* bereits geschlossen */ } dlg.remove(); if (onClose) onClose(); };
    const api_ = { close, setError: (m) => { err.textContent = m || ''; }, dlg };
    const buttons = actions.map((a) => {
      const b = h('button', { class: 'btn ' + (a.kind || ''), type: 'button' }, a.label);
      b.addEventListener('click', async () => {
        api_.setError('');
        b.disabled = true;
        try { await a.onClick(api_); } catch (e) { api_.setError(e.message); } finally { b.disabled = false; }
      });
      return b;
    });
    dlg.append(
      h('div', { class: 'modal-head' }, h('h2', null, title), h('button', { class: 'btn ghost icon', type: 'button', 'aria-label': 'Schließen', onclick: close }, '×')),
      h('div', { class: 'modal-body' }, body, err),
      h('div', { class: 'modal-foot' }, buttons));
    dlg.addEventListener('close', () => dlg.remove());
    document.body.append(dlg);
    dlg.showModal();
    return api_;
  }
  function confirmBox(title, text, okLabel = 'OK', danger = false) {
    return new Promise((resolve) => {
      let done = false;
      const m = modal({
        title, body: h('p', null, text),
        actions: [
          { label: 'Abbrechen', onClick: (x) => { done = true; x.close(); resolve(false); } },
          { label: okLabel, kind: danger ? 'danger' : 'primary', onClick: (x) => { done = true; x.close(); resolve(true); } },
        ],
        onClose: () => { if (!done) resolve(false); },
      });
      void m;
    });
  }

  function pager(box, total, page, size, onPage) {
    const pages = Math.max(1, Math.ceil(total / size));
    return h('div', { class: 'pager' },
      h('span', null, `${total} Treffer`),
      h('button', { class: 'btn small', type: 'button', disabled: page <= 1, onclick: () => onPage(page - 1) }, '‹ Zurück'),
      h('span', null, `Seite ${page} von ${pages}`),
      h('button', { class: 'btn small', type: 'button', disabled: page >= pages, onclick: () => onPage(page + 1) }, 'Weiter ›'));
  }

  // ------------------------------------------------------------------ Barcode (Code 39) und Etiketten
  const C39 = { '0': 'nnnwwnwnn', '1': 'wnnwnnnnw', '2': 'nnwwnnnnw', '3': 'wnwwnnnnn', '4': 'nnnwwnnnw', '5': 'wnnwwnnnn', '6': 'nnwwwnnnn', '7': 'nnnwnnwnw', '8': 'wnnwnnwnn', '9': 'nnwwnnwnn', A: 'wnnnnwnnw', B: 'nnwnnwnnw', C: 'wnwnnwnnn', D: 'nnnnwwnnw', E: 'wnnnwwnnn', F: 'nnwnwwnnn', G: 'nnnnnwwnw', H: 'wnnnnwwnn', I: 'nnwnnwwnn', J: 'nnnnwwwnn', K: 'wnnnnnnww', L: 'nnwnnnnww', M: 'wnwnnnnwn', N: 'nnnnwnnww', O: 'wnnnwnnwn', P: 'nnwnwnnwn', Q: 'nnnnnnwww', R: 'wnnnnnwwn', S: 'nnwnnnwwn', T: 'nnnnwnwwn', U: 'wwnnnnnnw', V: 'nwwnnnnnw', W: 'wwwnnnnnn', X: 'nwnnwnnnw', Y: 'wwnnwnnnn', Z: 'nwwnwnnnn', '-': 'nwnnnnwnw', '.': 'wwnnnnwnn', ' ': 'nwwnnnwnn', '*': 'nwnnwnwnn' };
  function barcodeSvg(text, quiet = 0) { // quiet = Ruhezone links und rechts (in Modulbreiten)
    const NS = 'http://www.w3.org/2000/svg';
    const data = '*' + String(text).toUpperCase() + '*';
    let x = 0;
    const bars = [];
    for (const ch of data) {
      const pat = C39[ch];
      if (!pat) continue;
      for (let i = 0; i < 9; i++) {
        const w = pat[i] === 'w' ? 3 : 1;
        if (i % 2 === 0) bars.push([x, w]);
        x += w;
      }
      x += 1; // Lücke zwischen den Zeichen
    }
    const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', `${-quiet} 0 ${x + 2 * quiet} 30`);
    svg.setAttribute('preserveAspectRatio', 'none');
    svg.setAttribute('class', 'barcode');
    svg.setAttribute('role', 'img');
    svg.setAttribute('aria-label', 'Barcode ' + text);
    for (const [bx, bw] of bars) {
      const r = document.createElementNS(NS, 'rect');
      r.setAttribute('x', bx); r.setAttribute('y', 0); r.setAttribute('width', bw); r.setAttribute('height', 30); r.setAttribute('fill', '#000');
      svg.append(r);
    }
    return svg;
  }
  // ------------------------------------------------------------------ Etiketten: Layouts, Variablen, Aufbau der Druckseiten
  // Ein Layout (vom Schulträger angelegt, Aufbau siehe lib/Labels.ps1) beschreibt Bogen, Etikett und frei platzierte Felder in Millimetern.
  // buildLabelDoc setzt daraus die Seiten zusammen; derselbe Code liefert die Vorschau im Editor, die Druckvorschau und den Druck.
  const MM_PX = 96 / 25.4;
  const LABEL_PAPERS = { A4: [210, 297], A5: [148, 210], Letter: [215.9, 279.4] };
  const LABEL_FONTS = { sans: 'Arial, Helvetica, sans-serif', serif: 'Georgia, "Times New Roman", serif', mono: 'ui-monospace, Menlo, Consolas, monospace' };
  // Variablen für Textfelder und Barcode: {name}, optional mit Umformung: {title|upper}, {title|lower}, {title|max:30} (kürzt mit …)
  const LABEL_VARS = [
    { key: 'invNo', label: 'Inventarnummer' },
    { key: 'title', label: 'Titel / Bezeichnung' },
    { key: 'creator', label: 'Autor / Hersteller' },
    { key: 'tenantName', label: 'Schule' },
    { key: 'kind', label: 'Grundart', get: (it) => TYPES[it.itemType] || '' },
    { key: 'category', label: 'Kategorie' },
    { key: 'location', label: 'Standort' },
    { key: 'serialNo', label: 'Seriennummer' },
    { key: 'condition', label: 'Zustand', get: (it) => it.itemCondition },
    { key: 'groupName', label: 'Gruppe / Set' },
    { key: 'groupCode', label: 'Gruppen-Code' },
    { key: 'acquiredYear', label: 'Anschaffungsjahr' },
    { key: 'isbn', label: 'ISBN' },
    { key: 'issn', label: 'ISSN' },
    { key: 'ean', label: 'EAN' },
    { key: 'publisher', label: 'Verlag' },
    { key: 'pubYear', label: 'Erscheinungsjahr' },
    { key: 'edition', label: 'Auflage' },
    { key: 'series', label: 'Reihe' },
    { key: 'pages', label: 'Seiten' },
    { key: 'language', label: 'Sprache' },
    { key: 'subjects', label: 'Schlagwörter' },
    { key: 'date', label: 'Druckdatum', get: () => fmtDate(todayIso()) },
    { key: 'year', label: 'Druckjahr', get: () => String(new Date().getFullYear()) },
    { key: 'n', label: 'Laufende Nummer im Druck', get: (it, c) => String(c.n) },
    { key: 'count', label: 'Anzahl der Etiketten im Druck', get: (it, c) => String(c.count) },
  ];
  const LABEL_VAR_MAP = Object.fromEntries(LABEL_VARS.map((v) => [v.key, v]));
  // Beispieldaten für Vorschau und Testdruck
  const LABEL_SAMPLES = [
    { name: 'Buch', item: { invNo: 'BIB-000123', title: 'Der kleine Prinz', creator: 'Antoine de Saint-Exupéry', tenantName: 'Grundschule Mitte', itemType: 'book', category: 'Kinderbuch', location: 'Regal 3', isbn: '9783792000007', publisher: 'Karl Rauch Verlag', pubYear: '2015', edition: '1. Auflage', language: 'Deutsch', acquiredYear: 2022 } },
    { name: 'Gerät mit langem Namen', item: { invNo: 'BIB-004711', title: 'Tablet Samsung Galaxy Tab A8 mit Schutzhülle und Ladekabel (Klassensatz 5a)', creator: 'Samsung', tenantName: 'Oberschule Nord', itemType: 'tablet', serialNo: 'R9YT30ABCDE', location: 'Medienraum', itemCondition: 'gut', groupName: 'Klassensatz 5a', groupCode: 'GR-0012' } },
  ];
  // Maße gängiger Etikettenbögen (Richtwerte; Ränder bei Bögen mittig gesetzt) und Rollen. Bitte mit dem Datenblatt der Etiketten vergleichen und mit einem Testdruck prüfen.
  const LABEL_PRESETS = [
    { name: '62 × 31 mm, 3 × 9 auf A4 (bisheriges Format)', w: 62, h: 31, cols: 3, rows: 9, gapX: 0, gapY: 0, mt: 8, ml: 8 },
    { name: '70 × 37 mm, 3 × 8 auf A4', w: 70, h: 37, cols: 3, rows: 8, gapX: 0, gapY: 0 },
    { name: '63,5 × 38,1 mm, 3 × 7 auf A4', w: 63.5, h: 38.1, cols: 3, rows: 7, gapX: 2.5, gapY: 0 },
    { name: '99,1 × 38,1 mm, 2 × 7 auf A4', w: 99.1, h: 38.1, cols: 2, rows: 7, gapX: 2.5, gapY: 0 },
    { name: '105 × 48 mm, 2 × 6 auf A4', w: 105, h: 48, cols: 2, rows: 6, gapX: 0, gapY: 0 },
    { name: '38,1 × 21,2 mm, 5 × 13 auf A4', w: 38.1, h: 21.2, cols: 5, rows: 13, gapX: 2.5, gapY: 0 },
    { name: 'Rolle 62 × 31 mm', roll: true, w: 62, h: 31 },
    { name: 'Rolle 62 × 29 mm', roll: true, w: 62, h: 29 },
    { name: 'Rolle 57 × 32 mm', roll: true, w: 57, h: 32 },
    { name: 'Rolle 29 × 90 mm', roll: true, w: 29, h: 90 },
  ];
  const labelTextEl = (o) => Object.assign({ type: 'text', bold: false, italic: false, upper: false, align: 'left', valign: 'top', font: 'sans', lines: 1, fit: false, size: 8 }, o);
  const DEFAULT_LABEL_SPEC = {
    v: 1, mode: 'sheet',
    page: { paper: 'A4', width: 210, height: 297, marginTop: 8, marginLeft: 8 },
    grid: { cols: 3, rows: 9, gapX: 0, gapY: 0 },
    label: { width: 62, height: 31, border: true, radius: 0 },
    elements: [
      labelTextEl({ x: 3, y: 2, w: 56, h: 3, text: '{tenantName}', size: 7, upper: true }),
      labelTextEl({ x: 3, y: 5.5, w: 56, h: 7.5, text: '{title}', size: 8.5, bold: true, lines: 2, fit: true }),
      { type: 'barcode', x: 3, y: 14, w: 56, h: 9, text: '{invNo}', size: 8, showText: false },
      labelTextEl({ x: 3, y: 24, w: 56, h: 4, text: '{invNo}', size: 8, align: 'center', valign: 'middle', font: 'mono' }),
    ],
  };
  const mmNum = (n) => Number(Number(n).toFixed(3));
  const fmtMm = (n) => Number(n).toLocaleString('de-DE', { maximumFractionDigits: 2 });
  const clampNum = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
  const cloneJson = (o) => JSON.parse(JSON.stringify(o));

  // Bringt ein Layout in eine in sich stimmige Form (Rolle: Seite = Etikett; Papierformat: Maße aus der Tabelle)
  function normalizeLabelSpec(spec) {
    const s = cloneJson(spec || DEFAULT_LABEL_SPEC);
    s.mode = s.mode === 'roll' ? 'roll' : 'sheet';
    s.page = Object.assign({ paper: 'A4', width: 210, height: 297, marginTop: 0, marginLeft: 0 }, s.page);
    s.grid = Object.assign({ cols: 1, rows: 1, gapX: 0, gapY: 0 }, s.grid);
    s.label = Object.assign({ width: 62, height: 31, border: false, radius: 0 }, s.label);
    s.elements = Array.isArray(s.elements) ? s.elements : [];
    if (s.mode === 'roll') {
      s.page = { paper: 'custom', width: s.label.width, height: s.label.height, marginTop: 0, marginLeft: 0 };
      s.grid = { cols: 1, rows: 1, gapX: 0, gapY: 0 };
    } else if (LABEL_PAPERS[s.page.paper]) {
      s.page.width = LABEL_PAPERS[s.page.paper][0];
      s.page.height = LABEL_PAPERS[s.page.paper][1];
    } else {
      s.page.paper = 'custom';
    }
    return s;
  }
  // Belegung des Papiers durch das Raster: Maße und ob es passt
  function labelGridInfo(spec) {
    const { page: p, grid: g, label: l } = spec;
    const needW = p.marginLeft + g.cols * l.width + (g.cols - 1) * g.gapX;
    const needH = p.marginTop + g.rows * l.height + (g.rows - 1) * g.gapY;
    return { per: g.cols * g.rows, needW: mmNum(needW), needH: mmNum(needH), okW: needW <= p.width + 0.5, okH: needH <= p.height + 0.5 };
  }
  function labelSummary(spec) {
    const s = normalizeLabelSpec(spec);
    const size = `${fmtMm(s.label.width)} × ${fmtMm(s.label.height)} mm`;
    if (s.mode === 'roll') return `Rolle · ${size}`;
    const paper = s.page.paper === 'custom' ? `${fmtMm(s.page.width)} × ${fmtMm(s.page.height)} mm` : s.page.paper;
    return `Bogen ${paper} · ${size} · ${s.grid.cols} × ${s.grid.rows} = ${s.grid.cols * s.grid.rows} Etiketten`;
  }

  // Ersetzt die Variablen eines Textes durch die Werte des Mediums. Unbekannte Variablen bleiben stehen, damit Tippfehler auffallen.
  function expandLabelText(tpl, item, ctx) {
    return String(tpl == null ? '' : tpl).replace(/\{([A-Za-z]+)((?:\|[a-z]+(?::\d{1,3})?)*)\}/g, (m, key, mods) => {
      const v = LABEL_VAR_MAP[key];
      if (!v) return m;
      let s = v.get ? v.get(item || {}, ctx || {}) : (item || {})[key];
      s = s === null || s === undefined ? '' : String(s);
      for (const mod of mods.split('|').filter(Boolean)) {
        const [name, arg] = mod.split(':');
        if (name === 'upper') s = s.toUpperCase();
        else if (name === 'lower') s = s.toLowerCase();
        else if (name === 'max' && arg) { const n = Number(arg); if (n > 0 && s.length > n) s = s.slice(0, Math.max(0, n - 1)).trimEnd() + '…'; }
      }
      return s;
    });
  }

  function labelElementNode(el, item, ctx) {
    const box = `left:${mmNum(el.x)}mm;top:${mmNum(el.y)}mm;width:${mmNum(el.w)}mm;height:${mmNum(el.h)}mm;`;
    if (el.type === 'rule') return h('div', { class: 'lbl-el lbl-rule', style: `left:${mmNum(el.x)}mm;top:${mmNum(el.y)}mm;width:${mmNum(el.w)}mm;height:0;border-top:${mmNum(el.h)}mm solid #000;` });
    if (el.type === 'box') return h('div', { class: 'lbl-el lbl-box', style: box + `border:${mmNum(el.stroke || 0.3)}mm solid #000;` });
    const value = expandLabelText(el.text, item, ctx);
    if (el.type === 'barcode') {
      const th = el.showText ? mmNum((el.size || 8) * 0.3528 * 1.25) : 0;
      const kids = [];
      const svg = value ? barcodeSvg(value, 10) : null;
      if (svg) {
        svg.style.cssText = `display:block;width:100%;height:${mmNum(Math.max(0.5, el.h - th))}mm`;
        kids.push(svg);
        if (el.showText) kids.push(h('div', { class: 'lbl-bctext', style: `font-size:${el.size || 8}pt;height:${th}mm;line-height:${th}mm` }, value));
      }
      return h('div', { class: 'lbl-el lbl-barcode', style: box }, kids);
    }
    const txt = el.upper ? value.toUpperCase() : value;
    const just = { top: 'flex-start', middle: 'center', bottom: 'flex-end' }[el.valign] || 'flex-start';
    const lines = clampNum(Number(el.lines) || 1, 1, 8);
    const inner = h('div', { class: 'lbl-txt', style: `text-align:${['left', 'center', 'right'].includes(el.align) ? el.align : 'left'};-webkit-line-clamp:${lines};` }, txt);
    return h('div', {
      class: 'lbl-el lbl-text', 'data-fit': el.fit ? '1' : null, 'data-lines': String(lines),
      style: box + `font-size:${el.size || 8}pt;font-weight:${el.bold ? 700 : 400};font-style:${el.italic ? 'italic' : 'normal'};font-family:${LABEL_FONTS[el.font] || LABEL_FONTS.sans};justify-content:${just};`,
    }, inner);
  }

  // Ein Etikett an der Stelle (x, y) mm der Seite. onEl(el, node, index) erlaubt dem Editor, die Elemente zu kennzeichnen.
  function labelNode(spec, item, ctx, x, y, frames, onEl) {
    const l = spec.label;
    const kids = (spec.elements || []).map((el, i) => { const n = labelElementNode(el, item, ctx); if (onEl) onEl(el, n, i); return n; });
    const frame = (l.border || frames)
      ? h('div', { class: 'lbl-frame' + (l.border ? '' : ' test'), style: l.radius ? `border-radius:${mmNum(l.radius)}mm` : null })
      : null;
    return h('div', { class: 'lbl-label', style: `left:${mmNum(x)}mm;top:${mmNum(y)}mm;width:${mmNum(l.width)}mm;height:${mmNum(l.height)}mm` }, frame, kids);
  }

  // Alle Seiten für die Medien: jedes copies-mal, ab dem Etikett skip + 1 des ersten Bogens (angebrochene Bögen). onlyFirstPage: nur die erste Seite (Vorschau).
  function buildLabelDoc(specIn, items, { skip = 0, copies = 1, frames = false, onlyFirstPage = false } = {}) {
    const spec = normalizeLabelSpec(specIn);
    const { page: p, grid: g, label: l } = spec;
    const seq = [];
    for (const it of items) for (let c = 0; c < copies; c++) seq.push(it);
    const count = seq.length;
    const per = g.cols * g.rows;
    const first = spec.mode === 'roll' ? 0 : clampNum(Math.floor(skip) || 0, 0, per - 1);
    const pages = [];
    const pageNode = () => h('div', { class: 'lbl-page', style: `width:${mmNum(p.width)}mm;height:${mmNum(p.height)}mm` });
    seq.forEach((it, i) => {
      const idx = first + i;
      const pg = Math.floor(idx / per);
      if (onlyFirstPage && pg > 0) return;
      const pos = idx % per;
      if (!pages[pg]) pages[pg] = pageNode();
      const x = p.marginLeft + (pos % g.cols) * (l.width + g.gapX);
      const y = p.marginTop + Math.floor(pos / g.cols) * (l.height + g.gapY);
      pages[pg].append(labelNode(spec, it, { n: i + 1, count }, x, y, frames));
    });
    const out = pages.filter(Boolean);
    if (!out.length) out.push(pageNode());
    return { node: h('div', { class: 'lbl-doc' }, out), pages: Math.floor((first + Math.max(count, 1) - 1) / per) + 1, count };
  }

  // Textfelder mit „Schrift verkleinern“: so lange verkleinern, bis der Text in die erlaubten Zeilen und das Feld passt. Das Element muss im Dokument stehen.
  function fitLabelTexts(root) {
    root.querySelectorAll('.lbl-text[data-fit="1"]').forEach((box) => {
      const inner = box.firstElementChild;
      if (!inner) return;
      const lines = Number(box.getAttribute('data-lines')) || 1;
      let size = parseFloat(box.style.fontSize) || 8;
      box.classList.add('fitting');
      for (let guard = 0; guard < 80 && size > 4; guard++) {
        let lh = parseFloat(getComputedStyle(inner).lineHeight);
        if (!Number.isFinite(lh) || lh <= 0) lh = size * (96 / 72) * 1.15;
        const maxH = Math.min(box.clientHeight, lines * lh) + 0.5;
        if (inner.scrollHeight <= maxH && inner.scrollWidth <= box.clientWidth + 0.5) break;
        size = Math.round((size - 0.25) * 100) / 100;
        box.style.fontSize = size + 'pt';
      }
      box.classList.remove('fitting');
    });
  }

  // Verkleinerte Vorschau einer Seite (maxPx = Breite auf dem Bildschirm)
  function scaledLabelPreview(docNode, pageW, pageH, maxPx) {
    const k = Math.min(1, maxPx / (pageW * MM_PX));
    const wrap = h('div', { class: 'lbl-preview', style: `width:${Math.ceil(pageW * MM_PX * k)}px;height:${Math.ceil(pageH * MM_PX * k)}px` },
      h('div', { class: 'lbl-scale', style: `width:${mmNum(pageW)}mm;height:${mmNum(pageH)}mm;transform:scale(${k});transform-origin:0 0` }, docNode));
    requestAnimationFrame(() => fitLabelTexts(wrap));
    return wrap;
  }

  // @page (Papiergröße beim Drucken): Ein <style>-Element mit Inhalt verbietet die Content-Security-Policy (style-src 'self');
  // ein per Skript angelegtes Stylesheet (adoptedStyleSheets) ist erlaubt.
  const LABEL_PAGE_SHEET = (typeof CSSStyleSheet === 'function' && 'replaceSync' in CSSStyleSheet.prototype && 'adoptedStyleSheets' in document) ? new CSSStyleSheet() : null;
  function setLabelPageRule(css) {
    if (LABEL_PAGE_SHEET) {
      LABEL_PAGE_SHEET.replaceSync(css);
      if (css && !document.adoptedStyleSheets.includes(LABEL_PAGE_SHEET)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, LABEL_PAGE_SHEET];
      return;
    }
    let st = document.getElementById('lbl-page-style');
    if (!css) { if (st) st.remove(); return; }
    if (!st) { st = h('style', { id: 'lbl-page-style' }); document.head.append(st); }
    st.textContent = css;
  }

  // Druckt die Seiten: Seitengröße und Rand legt das Layout fest (@page), die Seiten stehen im Druckbereich der Seite.
  function printLabelDoc(specIn, items, opts) {
    const spec = normalizeLabelSpec(specIn);
    const doc = buildLabelDoc(spec, items, opts);
    const area = document.getElementById('print-area');
    area.replaceChildren(doc.node);
    area.classList.add('measuring');
    fitLabelTexts(area);
    area.classList.remove('measuring');
    setLabelPageRule(`@page { size: ${mmNum(spec.page.width)}mm ${mmNum(spec.page.height)}mm; margin: 0; }`);
    window.print();
  }
  window.addEventListener('afterprint', () => {
    document.getElementById('print-area').replaceChildren();
    setLabelPageRule('');
  });

  // Dialog „Etiketten drucken“: Layout, Anzahl je Medium, Startposition auf dem Bogen, Vorschau
  async function printLabels(items) {
    let layouts;
    try { layouts = (await api('GET', '/api/label-layouts')).layouts; } catch (e) { toast(e.message, true); return; }
    if (!layouts.length) layouts = [{ id: 0, name: 'Standard 62 × 31 mm', isDefault: true, spec: DEFAULT_LABEL_SPEC }];
    let remembered = '';
    try { remembered = localStorage.getItem('bibLabelLayout') || ''; } catch { /* Speicher nicht verfügbar */ }
    const start = layouts.find((x) => String(x.id) === remembered) || layouts.find((x) => x.isDefault) || layouts[0];
    const layoutSel = select(layouts.map((x) => [String(x.id), x.name + (x.isDefault ? ' (Standard)' : '')]), String(start.id), () => draw(), { 'aria-label': 'Layout' });
    const copiesIn = h('input', { type: 'number', min: '1', max: '50', value: '1', oninput: () => draw() });
    const skipIn = h('input', { type: 'number', min: '1', max: '1', value: '1', oninput: () => draw() });
    const skipField = field('Erstes Etikett auf dem Bogen', skipIn, 'Für angebrochene Bögen: ab dem wievielten Etikett gedruckt wird (zeilenweise von links oben gezählt).');
    const info = h('p', { class: 'muted' });
    const preview = h('div', { class: 'lbl-preview-box' });
    const cur = () => layouts.find((x) => String(x.id) === layoutSel.value) || start;
    function draw() {
      const spec = normalizeLabelSpec(cur().spec);
      const copies = clampNum(Math.floor(Number(copiesIn.value)) || 1, 1, 50);
      const per = spec.grid.cols * spec.grid.rows;
      skipIn.max = String(per);
      skipField.hidden = spec.mode === 'roll';
      const skip = spec.mode === 'roll' ? 0 : clampNum((Math.floor(Number(skipIn.value)) || 1) - 1, 0, per - 1);
      const doc = buildLabelDoc(spec, items, { skip, copies, frames: true, onlyFirstPage: true });
      const count = items.length * copies;
      const pages = Math.floor((skip + Math.max(count, 1) - 1) / per) + 1;
      info.textContent = `${count} ${count === 1 ? 'Etikett' : 'Etiketten'} auf ${pages} ${pages === 1 ? 'Seite' : 'Seiten'} · ${labelSummary(spec)}` + (cur().note ? ' · ' + cur().note : '');
      clear(preview);
      preview.append(scaledLabelPreview(doc.node, spec.page.width, spec.page.height, 420));
    }
    modal({
      title: 'Etiketten drucken', wide: true,
      body: h('div', { class: 'form-grid' },
        field('Layout', layoutSel, 'Die Layouts legt der Schulträger fest.'), field('Etiketten je Medium', copiesIn), skipField,
        h('div', { class: 'field full' }, info, preview),
        h('div', { class: 'field full' }, h('div', { class: 'hint' }, 'Beim Drucken im Druckdialog des Browsers „Skalierung: 100 % / Tatsächliche Größe“ wählen, Ränder „Keine“ und die Papiergröße des Layouts einstellen.'))),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Drucken', kind: 'primary',
        onClick: async () => {
          const spec = normalizeLabelSpec(cur().spec);
          const per = spec.grid.cols * spec.grid.rows;
          const skip = spec.mode === 'roll' ? 0 : clampNum((Math.floor(Number(skipIn.value)) || 1) - 1, 0, per - 1);
          try { localStorage.setItem('bibLabelLayout', layoutSel.value); } catch { /* ignorieren */ }
          printLabelDoc(spec, items, { skip, copies: clampNum(Math.floor(Number(copiesIn.value)) || 1, 1, 50) });
        },
      }],
    });
    draw();
  }


  // ------------------------------------------------------------------ Anmeldung / Shell
  function showLogin(msg, skipGuestCheck) {
    state.me = null;
    applySchoolTheme(null);
    applyBrand();
    clear($app);
    const user = h('input', { type: 'text', name: 'username', autocomplete: 'username', required: true, autocapitalize: 'none', spellcheck: 'false' });
    const pass = h('input', { type: 'password', name: 'password', autocomplete: 'current-password', required: true });
    const err = h('div', { class: 'form-error', role: 'alert' }, msg || '');
    const btn = h('button', { class: 'btn primary big', type: 'submit' }, 'Anmelden');
    const form = h('form', {
      class: 'login-box card',
      onsubmit: async (e) => {
        e.preventDefault();
        err.textContent = ''; btn.disabled = true;
        try {
          state.me = await api('POST', '/api/login', { username: user.value, password: pass.value });
          pass.value = '';
          startApp();
        } catch (ex) { err.textContent = ex.message; pass.value = ''; pass.focus(); }
        finally { btn.disabled = false; }
      },
    },
      h('h2', null, 'Anmelden'),
      h('p', { class: 'muted' }, 'Mit dem Schulkonto – Benutzername und Passwort wie am Schulcomputer.'),
      field('Benutzername', user), field('Passwort', pass), err, btn);
    const showTitle = BRAND.title && BRAND.title !== BRAND.product;
    const hero = h('header', { class: 'login-hero' },
      h('div', { class: 'login-logo' }, brandMark('xl')),
      h('h1', null, wordmark('xl')),
      h('p', { class: 'login-tag' }, BRAND.productLong),
      showTitle ? h('p', { class: 'login-sub' }, BRAND.title) : null,
      BRAND.subtitle ? h('p', { class: 'login-sub' }, BRAND.subtitle) : null);
    // Dekoration: Bücherstapel und Havel-Welle (reines CSS, für Bildschirmleser ausgeblendet)
    const deco = h('div', { class: 'login-deco', 'aria-hidden': 'true' }, ['b1', 'b2', 'b3', 'b4', 'b5'].map((c) => h('span', { class: 'deco-book ' + c })));
    $app.append(h('div', { class: 'login-wrap' }, deco, hero, form, siteFooter()));
    user.focus();
    // Notfallzugang eingeschaltet (der Server antwortet nur in einem erlaubten Netz mit active = true)
    api('GET', '/api/rescue/hint').then((r) => {
      if (!r || !r.active || state.me || !form.isConnected) return;
      const until = r.expiresAt ? fmtDateTime(r.expiresAt) : '';
      form.prepend(h('div', { class: 'login-rescue', role: 'status' },
        h('strong', null, '🚨 Notfallzugang eingeschaltet'), until ? ` (bis ${until})` : '',
        h('br'), 'Schulträger-Administration: Benutzername ', h('code', null, r.sam), ' und den Notfallcode der Serveradministration eingeben.'));
    }).catch(() => {});
    // AD nicht eingerichtet / nicht erreichbar (ab 19.2): allgemeiner Hinweis ohne technische Einzelheiten. Der Server antwortet nur mit
    // ok/unreachable/notConfigured aus dem Speicher; die Seite fragt jede Minute nach, solange sie offen ist, damit der Hinweis von selbst verschwindet.
    const adNote = h('div', { class: 'login-ad', role: 'status' });
    adNote.hidden = true;
    form.querySelector('p.muted').after(adNote);
    const adCheck = () => {
      if (state.me || !form.isConnected) return;
      api('GET', '/api/ad/status').then((r) => {
        if (state.me || !form.isConnected) return;
        const st = r && r.status;
        const txt = st === 'unreachable' ? ['⚠️ Die Anmeldung über das Active Directory ist derzeit nicht möglich.', 'Anmelden können sich im Moment nur lokale Konten. Bitte versuchen Sie es mit Ihrem Schulkonto später erneut.']
          : st === 'notConfigured' ? ['ℹ️ Active Directory ist nicht eingerichtet.', 'Die Anmeldung ist nur mit lokalen Konten möglich.'] : null;
        adNote.hidden = !txt;
        adNote.className = 'login-ad' + (st === 'unreachable' ? ' login-ad-bad' : '');
        adNote.replaceChildren(...(txt ? [h('strong', null, txt[0]), h('br'), txt[1]] : []));
      }).catch(() => { /* nur ein Hinweis: bei Fehlern (auch 429) nichts anzeigen und nicht blockieren */ })
        .finally(() => { if (!state.me && form.isConnected) setTimeout(adCheck, 60000); });
    };
    adCheck();
    // Im Netz einer Schule mit „Stöbern ohne Anmeldung“: Weg dorthin anbieten
    if (!skipGuestCheck) {
      guestInfo().then((g) => {
        if (!g || state.me || !form.isConnected) return;
        form.after(h('div', { class: 'login-guest card' },
          h('p', null, 'Sie sind im Netz der Schule ', h('strong', null, (g.school && g.school.name) || ''), '. Im Bestand stöbern geht auch ohne Anmeldung.'),
          h('button', { class: 'btn big', type: 'button', onclick: () => startGuest(g) }, '🔎 Ohne Anmeldung stöbern')));
      });
    }
  }

  // ------------------------------------------------------------------ Temporäres Einrichtungskonto (ab 17.1)
  // Nach der Erstinstallation meldet sich die Schulträger-Administration mit „einrichtung“ und dem Einmalkennwort des Installers an.
  // Das Kennwort muss sofort ersetzt werden; der Server lässt bis dahin nichts anderes zu.
  // kind = 'local' (ab 18.0): Pflicht-Kennwortwechsel eines lokalen Kontos (neu angelegt oder zurückgesetzt) über /api/my/password.
  function showSetupPassword(kind) {
    const local = kind === 'local';
    const min = (local && state.me && state.me.local && state.me.local.minPasswordLength) || 12;
    applySchoolTheme(null);
    applyBrand(local ? 'Kennwort ändern' : 'Einmalkennwort ändern');
    clear($app);
    const form = passwordChangeForm({
      local, min, big: true,
      onDone: (me) => {
        state.me = me;
        if (!local && (!location.hash || location.hash === '#/')) location.hash = '#/benutzerkonten';
        startApp();
        toast(local ? 'Kennwort geändert.' : 'Kennwort geändert. Legen Sie jetzt unter „Benutzerkonten“ ein eigenes Schulträger-Konto an oder richten Sie das AD ein.');
      },
    });
    const exp = state.me && state.me.setup && state.me.setup.expiresAt ? fmtDateTime(state.me.setup.expiresAt) : '';
    const box = h('div', { class: 'login-box card' },
      h('h2', null, local ? 'Kennwort ändern' : 'Einmalkennwort ändern'),
      h('p', { class: 'muted' }, local
        ? `Ihr Konto wurde von der Schulträger-Administration angelegt oder das Kennwort wurde zurückgesetzt. Bitte vergeben Sie jetzt ein eigenes Kennwort (mindestens ${min} Zeichen, ohne Ihren Anmeldenamen).`
        : 'Sie sind mit dem temporären Einrichtungskonto angemeldet. Bitte ersetzen Sie das Einmalkennwort aus der Installation durch ein eigenes (mindestens 12 Zeichen).'),
      !local && exp ? h('p', { class: 'muted' }, 'Das Konto gilt bis ' + exp + ' und wird geschlossen, sobald sich ein Schulträger-Administrator anmeldet.') : null,
      form.el,
      h('button', { class: 'btn ghost', type: 'button', onclick: logout }, 'Abmelden'));
    $app.append(h('div', { class: 'login-wrap' }, h('header', { class: 'login-hero' }, h('div', { class: 'login-logo' }, brandMark('xl')), h('h1', null, wordmark('xl'))), box, siteFooter()));
    form.focus();
  }
  // Formular „Kennwort ändern“ (Einrichtungskonto oder lokales Konto). Rückgabe: { el, focus }
  function passwordChangeForm({ local, min, big, onDone }) {
    const cur = h('input', { type: 'password', name: 'current', autocomplete: 'current-password', required: true });
    const pw1 = h('input', { type: 'password', name: 'password', autocomplete: 'new-password', required: true, minlength: String(min) });
    const pw2 = h('input', { type: 'password', name: 'password2', autocomplete: 'new-password', required: true, minlength: String(min) });
    const err = h('div', { class: 'form-error', role: 'alert' });
    const btn = h('button', { class: 'btn primary' + (big ? ' big' : ''), type: 'submit' }, 'Kennwort ändern');
    const el = h('form', {
      onsubmit: async (e) => {
        e.preventDefault();
        err.textContent = '';
        if (pw1.value.length < min) { err.textContent = `Das neue Kennwort muss mindestens ${min} Zeichen lang sein.`; pw1.focus(); return; }
        if (pw1.value !== pw2.value) { err.textContent = 'Die beiden neuen Kennwörter stimmen nicht überein.'; pw2.focus(); return; }
        btn.disabled = true;
        try {
          const me = await api('POST', local ? '/api/my/password' : '/api/setup/password', { current: cur.value, password: pw1.value });
          cur.value = ''; pw1.value = ''; pw2.value = '';
          onDone(me);
        } catch (ex) { err.textContent = ex.message; } finally { btn.disabled = false; }
      },
    }, field(local ? 'Bisheriges Kennwort' : 'Einmalkennwort', cur), field('Neues Kennwort', pw1), field('Neues Kennwort wiederholen', pw2), err, btn);
    return { el, focus: () => cur.focus() };
  }
  // Freiwilliger Kennwortwechsel eines lokalen Kontos (Schaltfläche in der Kopfzeile)
  function myPasswordDialog() {
    const min = (state.me.local && state.me.local.minPasswordLength) || 12;
    let m = null;
    const form = passwordChangeForm({ local: true, min, onDone: (me) => { state.me = me; m.close(); toast('Kennwort geändert. Andere angemeldete Sitzungen Ihres Kontos wurden beendet.'); } });
    m = modal({ title: 'Kennwort ändern', body: h('div', null, h('p', { class: 'muted' }, `Mindestens ${min} Zeichen, ohne Ihren Anmeldenamen.`), form.el), actions: [{ label: 'Schließen', onClick: (x) => x.close() }] });
    form.focus();
  }
  // Hinweisleiste über allen Seiten, solange das Einrichtungskonto offen ist (für das Konto selbst und für andere Schulträger-Admins)
  function setupBar(me) {
    const s = me.setup;
    if (!s) return null;
    const until = s.expiresAt ? fmtDateTime(s.expiresAt) : '';
    const text = s.self
      ? ['Temporäres Einrichtungskonto', until ? ` (gültig bis ${until})` : '', '. Legen Sie unter Benutzerkonten ein eigenes Schulträger-Konto an (oder richten Sie unter Einstellungen das Active Directory und unter Administratoren die echten Administratoren ein) und unter Schulen die Schulen. Die erste Anmeldung eines Schulträger-Administrators schließt dieses Konto.']
      : ['Das temporäre Einrichtungskonto „' + s.sam + '“ ist noch offen', until ? ` (bis ${until})` : '', '. Schließen Sie es, wenn die Einrichtung fertig ist.'];
    return h('div', { class: 'setup-bar', role: 'status' },
      h('span', { class: 'sb-text' }, h('span', { 'aria-hidden': 'true' }, '🛠️ '), h('strong', null, text[0]), text[1], text[2]),
      h('button', { class: 'btn small', type: 'button', onclick: closeSetupAccount }, 'Einrichtung abschließen'));
  }
  // Rote Leiste, solange der Notfallzugang eingeschaltet ist (für den Notfallzugang selbst und für alle anderen Schulträger-Admins)
  function rescueBar(me) {
    const r = me.rescue;
    if (!r) return null;
    const until = r.expiresAt ? fmtDateTime(r.expiresAt) : '';
    const why = r.reason ? ` Anlass: ${r.reason}.` : '';
    const text = r.self
      ? ['Notfallzugang', until ? ` (endet automatisch ${until})` : '', '. Sie sind als Schulträger-Administration ohne Active Directory angemeldet. Beheben Sie die Störung (z. B. unter Einstellungen → Active Directory) und beenden Sie den Notfallzugang danach.' + why]
      : ['Der Notfallzugang „' + r.sam + '“ ist eingeschaltet', until ? ` (bis ${until})` : '', '. Jede Anmeldung damit wird protokolliert. Beenden Sie ihn, sobald er nicht mehr gebraucht wird.' + why];
    return h('div', { class: 'setup-bar rescue-bar', role: 'alert' },
      h('span', { class: 'sb-text' }, h('span', { 'aria-hidden': 'true' }, '🚨 '), h('strong', null, text[0]), text[1], text[2], rescueAdText(r.ad)),
      h('button', { class: 'btn small danger', type: 'button', onclick: endRescue }, 'Notfallzugang beenden'));
  }
  // Zustand der Domänencontroller in der Notfall-Leiste (ab 19.0; Stand aus dem Speicher des Servers, ohne neue AD-Verbindung)
  function rescueAdText(ad) {
    if (!ad) return '';
    if (!ad.enabled) return ' Active Directory: nicht eingerichtet.';
    const n = ad.total === 1 ? '1 Domänencontroller' : `${ad.total} Domänencontroller`;
    let t = ` Active Directory (${n}): `;
    if (ad.down && ad.down >= ad.total) t += 'zuletzt keiner erreichbar.';
    else if (ad.down) t += `${ad.down} zuletzt nicht erreichbar, ${ad.ok} erreichbar.`;
    else if (ad.ok) t += ad.ok === ad.total ? 'zuletzt erreichbar.' : `${ad.ok} zuletzt erreichbar, ${ad.unknown} noch nicht geprüft.`;
    else t += 'seit dem Start noch nicht geprüft.';
    if (ad.lastError) t += ` Letzter Fehler: ${ad.lastError.replace(/\.+$/, '')}.`;
    return t;
  }
  // ------------------------------------------------------------------ Warnung: AD nicht eingerichtet / nicht erreichbar (ab 19.1)
  // Zustand kommt mit /api/me und danach jede Minute über /api/ad/health (der Server prüft im Hintergrund; die Abfrage verlängert die Sitzung nicht).
  // Schulträger: alle Zustände mit Einzelheiten; Bibliotheksadmins: nur „nicht erreichbar“/„Einrichtung fehlerhaft“ ohne Technik; sonst niemand.
  // Ist der Notfallzugang eingeschaltet, zeigt dessen rote Leiste den AD-Zustand bereits – dann keine zweite Leiste.
  const AD_OFF_HIDDEN = 'sam.adoff.hidden';
  const AD_SETTINGS_HREF = '#/einstellungen?abschnitt=ad';
  function adBar(me) {
    const a = me && me.adHealth;
    if (!a || me.rescue || me.guest) return null;
    const owner = a.audience === 'owner';
    const link = owner ? h('a', { class: 'ad-link', href: AD_SETTINGS_HREF }, 'Einstellungen → Active Directory') : null;
    const checked = owner && a.checkedAt ? h('span', { class: 'ad-meta' }, ` Zuletzt geprüft ${fmtDateTime(a.checkedAt)}.`) : null;
    const bar = (cls, role, icon, title, parts, actions) => h('div', { class: 'setup-bar ad-bar ' + cls, role, 'data-ad': a.state },
      h('span', { class: 'sb-text' }, h('span', { 'aria-hidden': 'true' }, icon + ' '), h('strong', null, title), ...parts), ...(actions || []));
    switch (a.state) {
      case 'down': {
        const n = a.total === 1 ? 'Der Domänencontroller ist' : `Keiner der ${a.total} Domänencontroller ist`;
        return bar('ad-down', 'alert', '⚠️', 'Active Directory nicht erreichbar.', [
          ` ${n} erreichbar${a.since ? ` (seit ${fmtDateTime(a.since)})` : ''}. Anmeldungen mit dem Schulkonto und der AD-Abgleich schlagen fehl; lokale Konten funktionieren weiter.`,
          owner && a.lastError ? ` Letzter Fehler${a.lastErrorAt ? ' ' + fmtDateTime(a.lastErrorAt) : ''}: ${a.lastError.replace(/\.+$/, '')}.` : '',
          owner ? checked : ' Bitte die Schulträger-Administration bzw. die IT informieren.',
          owner ? ' Die Meldung verschwindet von selbst, sobald ein Server wieder antwortet.' : ''],
        owner ? [adCheckButton(), link] : []);
      }
      case 'config':
        return bar('ad-config', 'alert', '⚠️', 'Active Directory: Anmeldung über das AD gestört.', [
          owner ? ` Die Domänencontroller antworten, aber: ${(a.configError || 'Einrichtung fehlerhaft').replace(/\.+$/, '')}.` : ' Anmeldungen mit dem Schulkonto schlagen derzeit fehl; lokale Konten funktionieren weiter. Bitte die Schulträger-Administration informieren.',
          owner ? checked : ''],
        owner ? [adCheckButton(), link] : []);
      case 'degraded':
        if (!owner) return null;
        return bar('ad-degraded', 'status', 'ℹ️', `${a.down} von ${a.total} Domänencontrollern nicht erreichbar.`, [
          ` Die Anmeldung läuft über die übrigen Server (Fail-Over). Nicht erreichbar: ${(a.downServers || []).join(', ')}.`, checked],
        [adCheckButton(), link]);
      case 'off': {
        if (!owner) return null;
        let hidden = false;
        try { hidden = localStorage.getItem(AD_OFF_HIDDEN) === '1'; } catch { /* Speicher nicht verfügbar */ }
        if (hidden) return null;
        const hide = h('button', { class: 'btn small ghost', type: 'button', title: 'In diesem Browser nicht mehr anzeigen (Einstellungen → Active Directory zeigt den Zustand weiterhin)', onclick: () => {
          try { localStorage.setItem(AD_OFF_HIDDEN, '1'); } catch { /* egal */ }
          renderTopBars();
        } }, 'Ausblenden');
        return bar('ad-off', 'status', 'ℹ️', 'Active Directory ist nicht eingerichtet.', [
          ' Es ist kein Domänencontroller eingetragen – anmelden können sich nur lokale Konten (Benutzerkonten). Wenn das so gewollt ist, blenden Sie den Hinweis aus.'],
        [link, hide]);
      }
      default: return null;
    }
  }
  function adCheckButton() {
    const b = h('button', { class: 'btn small', type: 'button', onclick: async () => {
      b.disabled = true; fill(b, 'Prüfe …');
      try {
        const a = await api('POST', '/api/admin/ad/health/check', {});
        applyAdHealth(a, true);
        toast(a.state === 'down' ? 'Weiterhin kein Domänencontroller erreichbar.' : a.state === 'config' ? 'Die Anmeldung des Dienstkontos scheitert weiterhin.' : a.state === 'degraded' ? 'Mindestens ein Domänencontroller ist erreichbar.' : 'Active Directory ist erreichbar.', a.state === 'down' || a.state === 'config');
      } catch (e) { toast(e.message, true); b.disabled = false; fill(b, 'Jetzt prüfen'); }
    } }, 'Jetzt prüfen');
    return b;
  }
  // Leisten oben neu aufbauen, ohne die Seite neu zu zeichnen
  function renderTopBars() {
    const shell = document.querySelector('.shell:not(.guest)');
    if (!shell || !state.me) return;
    const old = shell.querySelector(':scope > .top-bars');
    const bars = [rescueBar(state.me), adBar(state.me), setupBar(state.me)].filter(Boolean);
    const nb = bars.length ? h('div', { class: 'top-bars' }, bars) : null;
    if (old && nb) old.replaceWith(nb);
    else if (old) old.remove();
    else if (nb) shell.querySelector(':scope > header.topbar').after(nb);
    shell.classList.toggle('has-setup', !!nb);
  }
  function applyAdHealth(a, force) {
    if (!state.me || !a) return;
    const v = a.state === 'hidden' ? null : a;
    const key = (x) => (x ? JSON.stringify([x.state, x.total, x.down, x.since, x.lastErrorAt, x.configError, (x.downServers || []).join()]) : '');
    const changed = key(v) !== key(state.me.adHealth);
    state.me.adHealth = v;
    if (changed || force) renderTopBars();
  }
  let adPollTimer = null;
  function startAdPoll() {
    if (adPollTimer) { clearInterval(adPollTimer); adPollTimer = null; }
    const me = state.me;
    if (!me || me.guest || !(me.role === 'admin' || me.libraryAdmin)) return;
    adPollTimer = setInterval(async () => {
      if (!state.me || state.me.guest || document.hidden) return;
      try { applyAdHealth(await api('GET', '/api/ad/health')); } catch { /* nur eine Hilfe; 401 zeigt die Anmeldung */ }
    }, 60000);
  }

  async function endRescue() {
    const self = state.me && state.me.rescue && state.me.rescue.self;
    const ok = await confirmBox('Notfallzugang beenden?', self
      ? 'Der Notfallzugang wird sofort beendet und Sie werden abgemeldet. Erneut einschalten lässt er sich nur auf dem Server (Start-Bibliothek.ps1 -RescueMode).'
      : 'Der Notfallzugang wird sofort beendet; seine Sitzungen enden. Erneut einschalten lässt er sich nur auf dem Server (Start-Bibliothek.ps1 -RescueMode).', 'Beenden', true);
    if (!ok) return;
    try {
      const r = await api('POST', '/api/rescue/end', {});
      if (r.loggedOut) { state.me = null; showLogin('Der Notfallzugang ist beendet.', true); return; }
      state.me.rescue = null;
      renderShell(); renderRoute();
      toast('Der Notfallzugang ist beendet.');
    } catch (e) { toast(e.message, true); }
  }
  async function closeSetupAccount() {
    const self = state.me && state.me.setup && state.me.setup.self;
    const ok = await confirmBox('Einrichtung abschließen?', self
      ? 'Das temporäre Einrichtungskonto wird endgültig geschlossen und Sie werden abgemeldet. Prüfen Sie vorher, dass sich ein Schulträger-Administrator anmelden kann (AD-Anbindung und Einträge unter „Administratoren“). Ein geschlossenes Einrichtungskonto lässt sich nicht wieder öffnen.'
      : 'Das temporäre Einrichtungskonto wird endgültig geschlossen; seine Sitzungen enden sofort.', 'Abschließen', true);
    if (!ok) return;
    try {
      const r = await api('POST', '/api/setup/close', {});
      if (r.loggedOut) { state.me = null; showLogin('Die Einrichtung ist abgeschlossen. Bitte melden Sie sich mit Ihrem Administratorkonto an.', true); return; }
      state.me.setup = null;
      renderShell(); renderRoute();
      toast('Das temporäre Einrichtungskonto ist geschlossen.');
    } catch (e) { toast(e.message, true); }
  }

  // ------------------------------------------------------------------ Stöbern ohne Anmeldung (ab 16.5)
  // Nur im Netz einer Schule, die es eingeschaltet hat. Gäste haben keine Rechte und keine Sitzung; sie sehen nur „Stöbern“ (Medien aus freigegebenen Gruppen).
  async function guestInfo() {
    try { const g = await api('GET', '/api/guest'); return g && g.available ? g : null; } catch { return null; }
  }
  function startGuest(g) {
    const r = currentRoute();
    // Eine Seite, die eine Anmeldung braucht (z. B. ein Lesezeichen auf „Ausleihe“): erst stöbern, das Anmeldefenster führt danach dorthin
    const wanted = r.id && r.id !== 'stoebern' && NAV.some((n) => n.id === r.id) ? location.hash : '';
    state.me = { guest: true, role: 'guest', name: '', permissions: [], libraryAdmin: false, school: g.school || null, tenantId: g.school ? g.school.id : '', kinds: g.kinds || [], settings: Object.assign({ crossTenantCatalog: false }, g.settings || {}) };
    startApp();
    if (wanted) loginDialog('Für diese Seite melden Sie sich bitte an.', wanted);
  }
  // Anmeldefenster über der aktuellen Seite: Nach der Anmeldung bleibt man, wo man war (z. B. auf der Titelseite zum Vormerken) – oder es geht zu target.
  function loginDialog(reason, target) {
    const user = h('input', { type: 'text', name: 'username', autocomplete: 'username', required: true, autocapitalize: 'none', spellcheck: 'false' });
    const pass = h('input', { type: 'password', name: 'password', autocomplete: 'current-password', required: true });
    let busy = false;
    let m = null;
    const submit = async () => {
      if (busy) return;
      if (!user.value.trim() || !pass.value) { (user.value.trim() ? pass : user).focus(); throw new Error('Bitte Benutzername und Passwort eingeben.'); }
      busy = true;
      try {
        const me = await api('POST', '/api/login', { username: user.value, password: pass.value });
        pass.value = '';
        m.close();
        state.me = me;
        if (target) history.replaceState(null, '', target);
        startApp();
        toast(me.name ? `Angemeldet als ${naturalName(me.name)}.` : 'Angemeldet.');
      } catch (ex) { pass.value = ''; pass.focus(); throw ex; } finally { busy = false; }
    };
    const go = () => { m.setError(''); submit().catch((ex) => m.setError(ex.message)); };
    // Eingabetaste in den Feldern meldet an (die Knöpfe stehen in der Fußzeile des Fensters, außerhalb des Formulars)
    const form = h('form', { class: 'login-form', onsubmit: (e) => { e.preventDefault(); go(); }, onkeydown: (e) => { if (e.key === 'Enter' && e.target.tagName === 'INPUT') { e.preventDefault(); go(); } } },
      reason ? h('p', { class: 'notice' }, reason) : null,
      h('p', { class: 'muted' }, 'Mit dem Schulkonto – Benutzername und Passwort wie am Schulcomputer.'),
      field('Benutzername', user), field('Passwort', pass));
    m = modal({ title: 'Anmelden', body: form, actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, { label: 'Anmelden', kind: 'primary', onClick: () => submit() }] });
    user.focus();
    return m;
  }

  // Rechte kommen vom Server (state.me.permissions) und gelten in der eigenen Schule; die Schulträger-Administration hat überall alle.
  const can = (p) => !!(state.me && Array.isArray(state.me.permissions) && state.me.permissions.includes(p));
  const hasAnyRight = () => !!(state.me && Array.isArray(state.me.permissions) && state.me.permissions.length);
  const isAdmin = () => !!(state.me && state.me.role === 'admin');
  const isLibAdmin = () => !!(state.me && state.me.libraryAdmin);
  const isGuest = () => !!(state.me && state.me.guest);
  // Lernende (keine Lehrkraft, keine Rechte): die Oberfläche spricht sie mit „du“ an, alle anderen mit „Sie“
  const isLearner = () => !!(state.me && state.me.role !== 'admin' && state.me.role !== 'teacher' && !hasAnyRight());
  // Anrede: Lernende der Grund- und Oberschule mit „du“; Oberstufe (Sekundarstufe II) und alle Erwachsenen mit „Sie“
  const usesDu = () => isLearner() && currentAge() !== 'gy';
  const du = (duText, sieText) => (usesDu() ? duText : sieText);
  // Text je Altersstufe: byAge({ gs: …, os: …, gy: … }, Standard)
  const byAge = (map, fallback) => { const a = currentAge(); return a && map[a] !== undefined ? map[a] : fallback; };
  // Vereinfachte Bedienung für Grundschulkinder (weniger Filter, einfache Wörter); Lehrkräfte behalten alle Filter
  const kidMode = () => isLearner() && currentAge() === 'gs';
  // Startseite: Personal mit irgendeinem Recht landet auf der Übersicht, alle anderen im Stöbern
  const homeRoute = () => (hasAnyRight() ? '#/dashboard' : isLibAdmin() ? '#/rechte' : '#/stoebern');

  // Navigation: nach Aufgaben gruppiert, jede Gruppe mit eigener Farbe; Gruppen lassen sich auf- und zuklappen (der Zustand bleibt im Browser).
  // Eine Gruppe erscheint nur, wenn die Person darin etwas sehen darf.
  const NAV_GROUPS = [
    { id: 'start', label: '' },
    { id: 'entdecken', label: 'Entdecken', color: 'green' },
    { id: 'ausleihe', label: 'Ausleihe', color: 'blue' },
    { id: 'medien', label: 'Medien', color: 'orange' },
    { id: 'schule', label: 'Meine Schule', color: 'purple' },
    { id: 'traeger', label: 'Schulträger', color: 'red' },
    { id: 'regeln', label: 'Medienregeln', color: 'teal' },
    { id: 'system', label: 'System', color: 'gray' },
  ];
  const NAV = [
    { id: 'dashboard', group: 'start', icon: '🏠', label: 'Übersicht', view: viewDashboard, need: 'staff' },
    { id: 'stoebern', group: 'entdecken', icon: '🔎', label: 'Stöbern', view: viewBrowse },
    { id: 'meine', group: 'entdecken', icon: '🎒', label: 'Meine Ausleihen', view: viewMine },
    { id: 'ausleihe', group: 'ausleihe', icon: '🔁', label: 'Ausleihe & Rückgabe', view: viewDesk, need: 'loans.manage' },
    { id: 'ausleihen', group: 'ausleihe', icon: '📋', label: 'Alle Ausleihen', view: viewLoans, need: 'loans.manage' },
    { id: 'vormerkungen', group: 'ausleihe', icon: '🔖', label: 'Vormerkungen', view: viewReservations, need: 'loans.manage' },
    { id: 'kalender', group: 'ausleihe', icon: '📅', label: 'Kalender & Reservierung', view: viewCalendar, need: 'bookings.create' },
    { id: 'bestand', group: 'medien', icon: '📚', label: 'Bestand', view: viewInventory, need: 'items.view' },
    { id: 'suche', group: 'medien', icon: '🏷️', label: 'Inventarnummer-Suche', view: viewLookup, need: 'items.view' },
    { id: 'gruppen', group: 'medien', icon: '🧺', label: 'Gruppen & Sets', view: viewGroups, need: 'items.view' },
    { id: 'kategorien', group: 'medien', icon: '🗂️', label: 'Kategorien', view: viewCategories, need: 'items.view' },
    { id: 'aenderungen', group: 'medien', icon: '✏️', label: 'Änderungsvorschläge', view: viewChanges, need: 'metaChanges' },
    { id: 'metadaten', group: 'medien', icon: '🪄', label: 'Metadaten-Manager', view: viewMetaManager, need: 'review' },
    { id: 'schaeden', group: 'medien', icon: '🩹', label: 'Schadenarten', view: viewDamageTypes, need: 'libadmin' },
    { id: 'statistik', group: 'schule', icon: '📊', label: 'Statistik', view: viewReports, need: 'reports.view' },
    { id: 'rechte', group: 'schule', icon: '🔐', label: 'Rechte & Benutzergruppen', view: viewPerms, need: 'libadmin' },
    { id: 'benutzer', group: 'schule', icon: '👥', label: 'Benutzer', view: viewUsers, need: 'libadmin' },
    { id: 'benachrichtigungen', group: 'schule', icon: '✉️', label: 'Benachrichtigungen', view: viewMail, need: 'libadmin' },
    { id: 'gastzugang', group: 'schule', icon: '🌐', label: 'Stöbern ohne Anmeldung', view: viewGuestSettings, need: 'libadmin' },
    { id: 'schulsicherung', group: 'schule', icon: '🗄️', label: 'Sicherung der Schule', view: viewSchoolBackup, need: 'libadmin' },
    // Schulträger (ab 17.0 in drei Gruppen): Organisation | Regeln für Medien | Technik
    { id: 'schulen', group: 'traeger', icon: '🏫', label: 'Schulen', view: viewTenants, need: 'admin' },
    { id: 'benutzerkonten', group: 'traeger', icon: '🔑', label: 'Benutzerkonten', view: viewLocalAccounts, need: 'admin' },
    { id: 'administratoren', group: 'traeger', icon: '🛡️', label: 'Administratoren', view: viewAdmins, need: 'admin' },
    { id: 'protokoll', group: 'traeger', icon: '📜', label: 'Protokoll', view: viewAudit, need: 'admin' },
    { id: 'updates', group: 'traeger', icon: '⬆️', label: 'Updates', view: viewUpdates, need: 'admin' },
    { id: 'grundarten', group: 'regeln', icon: '🧩', label: 'Grundarten', view: viewKinds, need: 'admin' },
    { id: 'inventarnummern', group: 'regeln', icon: '🔢', label: 'Inventarnummern', view: viewPatterns, need: 'admin' },
    { id: 'etiketten', group: 'regeln', icon: '🏷️', label: 'Etiketten-Layouts', view: viewLabelLayouts, need: 'admin' },
    { id: 'geraete-import', group: 'regeln', icon: '📥', label: 'Geräte-Import (Excel)', view: viewDeviceImport, need: 'admin' },
    { id: 'datenquellen', group: 'system', icon: '🔌', label: 'Datenquellen', view: viewSources, need: 'admin' },
    { id: 'einstellungen', group: 'system', icon: '⚙️', label: 'Einstellungen', view: viewSettings, need: 'admin' },
    { id: 'sicherung', group: 'system', icon: '💾', label: 'Sicherung', view: viewBackup, need: 'admin' },
  ];
  const NEEDS = {
    staff: () => hasAnyRight(), admin: () => isAdmin(), libadmin: () => isLibAdmin(),
    metaChanges: () => isAdmin() || isLibAdmin() || can('items.edit'), review: () => isAdmin() || isLibAdmin(),
  };
  const allowed = (n) => (isGuest() ? n.id === 'stoebern' : !n.need || (NEEDS[n.need] ? NEEDS[n.need]() : can(n.need)));
  // Frühere Adressen führen weiter zur passenden Seite
  const ROUTE_ALIASES = { zwischenspeicher: ['metadaten', 'tab=zwischenspeicher'], katalog: ['stoebern', 'ansicht=liste'], geraete: ['geraete-import', ''] };

  function currentRoute() {
    const raw = location.hash.replace(/^#\/?/, '');
    let [id, query] = raw.split('?');
    const alias = ROUTE_ALIASES[id];
    if (alias) { id = alias[0]; query = [alias[1], query].filter(Boolean).join('&'); }
    return { id: id || '', params: new URLSearchParams(query || '') };
  }
  function startApp() {
    // Temporäres Einrichtungskonto (ab 17.1): vor allem anderen das Einmalkennwort ersetzen
    if (state.me.setup && state.me.setup.mustChange) { showSetupPassword(); return; }
    if (state.me.local && state.me.local.mustChange) { showSetupPassword('local'); return; }
    applySchoolTheme(state.me.school);
    renderShell();
    if (!location.hash || !NAV.some((n) => n.id === currentRoute().id && allowed(n))) location.hash = homeRoute(); // löst hashchange -> renderRoute aus
    else renderRoute();
    setTimeout(autoNormalizeImages, 2500); // Titelbilder der Metadaten selbsttätig auf Standardgröße (nur Schulträger-Administration)
  }
  // Schulträger: aktive Schule wechseln (Kopfzeile, Übersicht)
  async function setActingTenant(id) {
    try {
      const r = await api('POST', '/api/session/tenant', { tenantId: id });
      state.me.actingTenant = r.actingTenant;
      state.me.school = r.school || null;
      applySchoolTheme(state.me.school);
      renderShell();
      renderRoute();
    } catch (e) { toast(e.message, true); }
  }

  const NAV_STORE = 'leihma.nav.closed'; // technischer Schlüssel aus Version 16 – bleibt
  const loadClosedGroups = () => { try { return new Set(JSON.parse(localStorage.getItem(NAV_STORE) || '[]')); } catch { return new Set(); } };
  const saveClosedGroups = (set) => { try { localStorage.setItem(NAV_STORE, JSON.stringify([...set])); } catch { /* Speicher nicht verfügbar */ } };
  const initials = (name) => String(name || '?').split(/[\s,]+/).filter(Boolean).slice(0, 2).map((w) => w[0].toUpperCase()).join('') || '?';
  const roleLabel = (me) => (me.role === 'admin' ? 'Schulträger-Administration' : me.libraryAdmin ? 'Bibliotheksadmin' : me.role === 'teacher' ? 'Lehrkraft' : 'Schülerin/Schüler');

  function renderShell() {
    clear($app);
    const me = state.me;
    applyKinds(me.kinds);
    if (me.guest) { renderGuestShell(me); return; }
    let switcher = null;
    if (me.role === 'admin') {
      switcher = select([['all', 'Alle Schulen'], ...me.tenants.map((t) => [t.id, t.name || t.shortName])], me.actingTenant || 'all', (v) => setActingTenant(v), { 'aria-label': 'Aktive Schule', class: 'school-switch' });
    }
    // Navigation: Gruppen als aufklappbare Abschnitte. Hat jemand nur eine Gruppe (Schülerinnen und Schüler), entfällt die Überschrift.
    const closed = loadClosedGroups();
    const groups = NAV_GROUPS.map((g) => ({ g, items: NAV.filter((n) => n.group === g.id && allowed(n)) })).filter((x) => x.items.length);
    const link = (n) => h('a', { href: '#/' + n.id, 'data-id': n.id, class: 'navlink' }, h('span', { class: 'ni', 'aria-hidden': 'true' }, n.icon), h('span', { class: 'nl' }, n.label));
    const flat = groups.filter((x) => x.g.label).length <= 1;
    const navKids = groups.map(({ g, items }) => {
      if (!g.label || flat) return h('div', { class: 'navgroup plain', 'data-c': g.color || '' }, items.map(link));
      const det = h('details', { class: 'navgroup', 'data-c': g.color, 'data-g': g.id, open: !closed.has(g.id) },
        h('summary', null, h('span', { class: 'ng-dot', 'aria-hidden': 'true' }), g.label), h('div', { class: 'ng-items' }, items.map(link)));
      det.addEventListener('toggle', () => { if (det.open) closed.delete(g.id); else closed.add(g.id); saveClosedGroups(closed); });
      return det;
    });
    const nav = h('nav', { class: 'sidenav', id: 'sidenav', 'aria-label': 'Hauptnavigation' }, navKids);
    // Schmale Bildschirme: Menü hinter einer Schaltfläche
    const setMenu = (open) => { nav.classList.toggle('open', open); menuBtn.setAttribute('aria-expanded', open ? 'true' : 'false'); };
    const menuBtn = h('button', { class: 'btn menu-toggle', type: 'button', 'aria-expanded': 'false', 'aria-controls': 'sidenav', onclick: () => setMenu(!nav.classList.contains('open')) },
      h('span', { 'aria-hidden': 'true' }, '☰'), h('span', { class: 'mt-label' }, ' Menü'));
    nav.addEventListener('click', (e) => { if (e.target.closest && e.target.closest('a')) setMenu(false); });
    const main = h('main', { id: 'main', tabindex: '-1' });
    const school = me.school;
    const schoolPill = school
      ? h('div', { class: 'school-pill', title: school.name }, schoolLogo(school), h('span', { class: 'sp-name' }, school.name || school.shortName))
      : (me.role === 'admin' ? h('div', { class: 'school-pill neutral' }, h('span', { class: 'sp-name' }, 'Schulträger')) : null);
    const bars = [rescueBar(me), adBar(me), setupBar(me)].filter(Boolean);
    const sbar = bars.length ? h('div', { class: 'top-bars' }, bars) : null;
    const shell = h('div', { class: 'shell' + (sbar ? ' has-setup' : '') },
      h('a', { class: 'skip', href: '#main', onclick: (e) => { e.preventDefault(); main.focus(); } }, 'Zum Inhalt springen'),
      h('header', { class: 'topbar' },
        menuBtn,
        h('a', { class: 'brand', href: homeRoute(), 'aria-label': `${BRAND.product} – Startseite` }, brandMark(), h('span', { class: 'brand-text' }, wordmark(), h('small', null, BRAND.productLong))),
        schoolPill,
        h('div', { class: 'spacer' }), switcher,
        h('div', { class: 'userchip' },
          h('span', { class: 'avatar', 'aria-hidden': 'true' }, initials(me.name)),
          h('div', { class: 'who' }, h('div', { class: 'who-name' }, me.name), h('small', null, roleLabel(me))),
          me.local ? h('button', { class: 'btn ghost small', type: 'button', title: 'Eigenes Kennwort ändern (lokales Konto)', onclick: myPasswordDialog }, 'Kennwort') : null,
          h('button', { class: 'btn', type: 'button', onclick: logout }, 'Abmelden'))),
      sbar, nav, main, siteFooter());
    shell.addEventListener('keydown', (e) => { if (e.key === 'Escape' && nav.classList.contains('open')) { setMenu(false); menuBtn.focus(); } });
    $app.append(shell);
    refreshChangeBadge();
    startAdPoll();
  }

  // Gäste (Stöbern ohne Anmeldung): schlichte Kopfzeile mit Schule und „Anmelden“, keine Navigation
  function renderGuestShell(me) {
    const main = h('main', { id: 'main', tabindex: '-1' });
    const school = me.school;
    $app.append(h('div', { class: 'shell guest' },
      h('a', { class: 'skip', href: '#main', onclick: (e) => { e.preventDefault(); main.focus(); } }, 'Zum Inhalt springen'),
      h('header', { class: 'topbar' },
        h('a', { class: 'brand', href: '#/stoebern', 'aria-label': `${BRAND.product} – Stöbern` }, brandMark(), h('span', { class: 'brand-text' }, wordmark(), h('small', null, BRAND.productLong))),
        school ? h('div', { class: 'school-pill', title: school.name }, schoolLogo(school), h('span', { class: 'sp-name' }, school.name || school.shortName)) : null,
        h('div', { class: 'spacer' }),
        h('span', { class: 'guest-note', title: 'Im Netz der Schule können alle im Bestand stöbern. Zum Vormerken und für „Meine Ausleihen“ bitte anmelden.' }, 'Stöbern ohne Anmeldung'),
        h('button', { class: 'btn primary', type: 'button', onclick: () => loginDialog() }, h('span', { 'aria-hidden': 'true' }, '🔐 '), 'Anmelden')),
      main, siteFooter()));
  }

  async function logout() {
    try { await api('POST', '/api/logout', {}); } catch { /* egal */ }
    history.replaceState(null, '', location.pathname);
    state.me = null;
    // Im Netz der Schule geht es ohne Anmeldung weiter mit dem Stöbern (gemeinsam genutzte Schulrechner)
    const g = await guestInfo();
    if (g) { startGuest(g); toast('Sie wurden abgemeldet.'); return; }
    showLogin('', true);
  }

  let activeToken = 0;
  async function renderRoute() {
    if (!state.me) return;
    const r = currentRoute();
    const node = NAV.find((n) => n.id === r.id && allowed(n));
    const main = document.getElementById('main');
    if (!node || !main) { if (main) { location.hash = homeRoute(); } return; }
    document.querySelectorAll('.sidenav a').forEach((a) => (a.getAttribute('data-id') === node.id ? a.setAttribute('aria-current', 'page') : a.removeAttribute('aria-current')));
    const grp = document.querySelector(`.sidenav details[data-g="${node.group}"]`);
    if (grp && !grp.open) grp.open = true;
    applyBrand(node.label);
    // Jede Ansicht wird in einen eigenen Container gerendert und erst eingehängt, wenn sie noch aktuell ist
    // (verhindert doppelte/vermischte Inhalte bei schnellen Routenwechseln).
    const token = ++activeToken;
    const box = h('div', { class: 'view view-' + node.id });
    try { await node.view(box, r.params); } catch (e) { clear(box); box.append(errorBox(e)); }
    if (token !== activeToken) return;
    main.replaceChildren(box);
    const scan = box.querySelector('input.scan, [data-autofocus]');
    if (scan) scan.focus();
  }
  window.addEventListener('hashchange', renderRoute);

  const kvRows = (pairs) => pairs.filter(([, v]) => v !== null && v !== undefined && v !== '' && v !== false).map(([k, v]) => [h('dt', null, k), h('dd', null, v)]);

  // ------------------------------------------------------------------ Stöbern (virtuelle Bibliothek)
  // Drei Ansichten unter #/stoebern:  Startseite (Regale, Themen) · Ergebnisse mit Filtern (?q=…&thema=…) · Titelseite (?titel=<Inventarnummer>).
  // Die Filter stehen in der Adresse: Zurück, Lesezeichen und Neuladen behalten die Auswahl.
  const BROWSE_KEYS = { q: 'q', typ: 'type', thema: 'subject', kat: 'category', sprache: 'lang', von: 'yearFrom', bis: 'yearTo', schule: 'school', autor: 'creator', frei: 'available', sort: 'sort', seite: 'page', mix: 'seed' };
  const BROWSE_SORTS = [['relevance', 'Passt am besten'], ['title', 'Titel A–Z'], ['new', 'Neu eingetroffen'], ['popular', 'Beliebt'], ['year', 'Neueste Ausgaben']];
  const SHELF_LINKS = { new: { sort: 'new' }, popular: { sort: 'popular' }, random: { sort: 'random' } };
  // Symbole für Themen (Schlagwörter): erstes passendes Muster gewinnt, sonst ein Buch
  const THEME_ICONS = [
    [/dino/, '🦕'], [/drache|fantasy|magie|zauber|hexe|fee/, '🐉'], [/pferd|pony|reit/, '🐴'], [/hund|welpe/, '🐶'], [/katze/, '🐱'], [/tier|zoo|vogel|bauernhof/, '🐾'],
    [/weltraum|planet|astronom|rakete|stern/, '🚀'], [/meer|ozean|wal|fisch|pirat/, '🌊'], [/abenteuer|entdeck|expedition/, '🧭'], [/krimi|detektiv|spannung|thriller|mord/, '🔍'],
    [/grusel|gespenst|geist|horror|vampir/, '👻'], [/freund/, '🤝'], [/famili|geschwister|eltern/, '👪'], [/lieb|romanze/, '❤️'], [/humor|witz|lustig|komik/, '😂'],
    [/comic|manga|graphic/, '💥'], [/märchen|sage|legende/, '🏰'], [/fußball|sport|ball/, '⚽'], [/musik|lied|band|oper/, '🎵'], [/kunst|malen|zeichn/, '🎨'],
    [/natur|wald|pflanz|umwelt|klima/, '🌿'], [/geschicht|mittelalter|ritter|antike|krieg/, '🏺'], [/mathe|zahl|rechnen/, '➗'], [/physik|chemie|experiment|naturwiss|technik/, '🔬'],
    [/computer|informatik|programm|internet|medien/, '💻'], [/sprache|englisch|französ|wörterbuch|grammatik|lesen lernen/, '🔤'], [/schule|lernen|unterricht/, '🏫'],
    [/brandenburg|havel|berlin|reise|land|stadt|geograf/, '🗺️'], [/kochen|essen|back/, '🍰'], [/gefühl|angst|mut|mobbing|psych/, '💭'], [/religion|ethik|philosoph/, '🕊️'],
    [/biograf|lebenslauf/, '👤'], [/gedicht|lyrik|poesie/, '✒️'], [/roman|erzählung|geschichten/, '📗'], [/sach|wissen|lexikon/, '💡'],
  ];
  const themeIcon = (label) => { const l = String(label).toLowerCase(); for (const [re, ic] of THEME_ICONS) if (re.test(l)) return ic; return '📖'; };
  const colorIndex = (s) => { let x = 7; for (const ch of String(s)) x = (x * 31 + ch.codePointAt(0)) >>> 0; return x % 8; };
  // Anzeigename aus dem AD: „Nachname, Vorname“ oder „Vorname Nachname“
  const naturalName = (name) => { const n = String(name || '').trim(); const i = n.indexOf(','); return i > 0 ? `${n.slice(i + 1).trim()} ${n.slice(0, i).trim()}`.trim() : n; };
  const firstName = (name) => naturalName(name).split(/\s+/)[0] || '';
  const greeting = () => (isGuest() ? byAge({ gs: 'Willkommen in der Bibliothek! 👋' }, 'Willkommen in der Bibliothek!')
    : !isLearner() ? `Hallo, ${naturalName(state.me.name)}!`
    : byAge({ gs: `Hallo ${firstName(state.me.name)}! 👋`, gy: `Willkommen, ${firstName(state.me.name)}.` }, `Hallo ${firstName(state.me.name)}!`));
  let lastBrowseHash = ''; // letzte Start- oder Ergebnisseite (für „Zurück“ auf der Titelseite)

  // Verfügbarkeit eines Werks (zusammengefasste Exemplare)
  function availInfo(it) {
    const loanable = it.loanableCopies ?? it.copies;
    if (!loanable) return { cls: 'none', short: 'vor Ort', long: 'nur zum Lesen vor Ort (nicht ausleihbar)' };
    if (it.availableCopies > 0) return { cls: 'ok', short: it.copies > 1 ? `${it.availableCopies} von ${loanable} da` : 'da', long: it.copies > 1 ? `${it.availableCopies} von ${loanable} Exemplaren verfügbar` : 'verfügbar' };
    return { cls: 'warn', short: 'ausgeliehen', long: it.copies > 1 ? 'alle Exemplare ausgeliehen' : 'ausgeliehen' };
  }
  const titleHref = (inv) => '#/stoebern?' + qs({ titel: inv });
  function bookCard(it) {
    const av = availInfo(it);
    return h('a', { class: 'bookcard', href: titleHref(it.invNo), 'aria-label': joinNice([it.title, it.creator, av.long]) },
      h('span', { class: 'bc-cover' }, coverImg(it.coverId, it.itemType, 'bookpic'), h('span', { class: 'bc-ribbon ' + av.cls, 'aria-hidden': 'true' }, av.short)),
      h('span', { class: 'bc-title', 'aria-hidden': 'true' }, it.title),
      h('span', { class: 'bc-sub', 'aria-hidden': 'true' }, it.creator || TYPES[it.itemType] || ''));
  }
  // Regal: waagerechte Reihe mit Blätter-Knöpfen; „Alle zeigen“ führt zur Ergebnisliste
  function shelfSection(title, items, moreHref, icon) {
    const list = h('ul', { class: 'shelf', role: 'list' }, items.map((it) => h('li', null, bookCard(it))));
    const scrollBy = (dir) => list.scrollBy({ left: dir * Math.max(200, list.clientWidth * 0.8), behavior: 'smooth' });
    const prev = h('button', { class: 'shelf-nav prev', type: 'button', 'aria-label': 'Zurückblättern', onclick: () => scrollBy(-1) }, '‹');
    const next = h('button', { class: 'shelf-nav next', type: 'button', 'aria-label': 'Weiterblättern', onclick: () => scrollBy(1) }, '›');
    // Blätter-Knöpfe nur zeigen, wenn es in die Richtung noch etwas zu sehen gibt
    const sync = () => { prev.disabled = list.scrollLeft <= 4; next.disabled = list.scrollLeft + list.clientWidth >= list.scrollWidth - 4; };
    list.addEventListener('scroll', debounce(sync, 60), { passive: true });
    if (typeof ResizeObserver === 'function') new ResizeObserver(sync).observe(list); else requestAnimationFrame(() => requestAnimationFrame(sync));
    return h('section', { class: 'shelf-sec', 'aria-label': title },
      h('div', { class: 'shelf-head' },
        h('h2', null, icon ? h('span', { class: 'sh-icon', 'aria-hidden': 'true' }, icon) : null, title),
        moreHref ? h('a', { class: 'btn small soft', href: moreHref }, 'Alle zeigen ›') : null),
      h('div', { class: 'shelf-wrap' }, prev, list, next));
  }

  // Suchfeld mit Vorschlägen beim Tippen (Titel, Personen, Themen). onSubmit(text) bei Enter/Suchen; onPick(kind, value) bei Person/Thema.
  let comboSeq = 0;
  function searchCombo({ value = '', placeholder, onSubmit, onPick, big = false, label = 'Suche' }) {
    const id = 'sugg' + (++comboSeq);
    const input = h('input', { type: 'search', class: 'sb-input', value, placeholder, autocomplete: 'off', spellcheck: 'false', enterkeyhint: 'search', maxlength: '100',
      role: 'combobox', 'aria-autocomplete': 'list', 'aria-expanded': 'false', 'aria-controls': id, 'aria-label': label });
    const list = h('ul', { class: 'suggest', id, role: 'listbox', hidden: true, 'aria-label': 'Vorschläge' });
    let opts = []; let active = -1; let seq = 0;
    const close = () => { list.hidden = true; input.setAttribute('aria-expanded', 'false'); input.removeAttribute('aria-activedescendant'); active = -1; };
    const setActive = (i) => {
      opts.forEach((o, k) => o.el.classList.toggle('active', k === i));
      active = i;
      if (i >= 0) { input.setAttribute('aria-activedescendant', opts[i].el.id); opts[i].el.scrollIntoView({ block: 'nearest' }); } else input.removeAttribute('aria-activedescendant');
    };
    const choose = (o) => {
      close();
      if (o.kind === 'title') location.hash = titleHref(o.inv);
      else if (onPick) onPick(o.kind, o.value);
    };
    const draw = (d) => {
      clear(list); opts = []; active = -1;
      const group = (title, rows) => {
        if (!rows.length) return;
        list.append(h('li', { class: 'sg-head', role: 'presentation' }, title));
        rows.forEach((o) => {
          o.el = h('li', { class: 'sg-opt', role: 'option', id: `${id}-${opts.length}`, onmousedown: (e) => e.preventDefault(), onclick: () => choose(o) }, o.view);
          opts.push(o); list.append(o.el);
        });
      };
      group('Titel', d.titles.map((t) => ({ kind: 'title', inv: t.invNo, view: [coverImg(t.coverId, t.itemType, 'mini'), h('span', { class: 'sg-text' }, h('strong', null, t.title), t.creator ? h('small', null, t.creator) : null)] })));
      group('Personen', d.creators.map((c) => ({ kind: 'creator', value: c.name, view: [h('span', { class: 'sg-ic', 'aria-hidden': 'true' }, '👤'), h('span', { class: 'sg-text' }, h('strong', null, c.name), h('small', null, plural(c.n, 'Titel', 'Titel')))] })));
      group('Themen', d.subjects.map((s) => ({ kind: 'subject', value: s.name, view: [h('span', { class: 'sg-ic', 'aria-hidden': 'true' }, themeIcon(s.name)), h('span', { class: 'sg-text' }, h('strong', null, s.name), h('small', null, plural(s.n, 'Titel', 'Titel')))] })));
      const has = opts.length > 0;
      list.hidden = !has; input.setAttribute('aria-expanded', has ? 'true' : 'false');
    };
    const fetchSugg = debounce(async () => {
      const q = input.value.trim();
      const my = ++seq;
      if (q.length < 2) { close(); return; }
      try { const d = await api('GET', '/api/browse/suggest?' + qs({ q })); if (my === seq && document.activeElement === input) draw(d); } catch { close(); }
    }, 180);
    input.addEventListener('input', fetchSugg);
    input.addEventListener('blur', () => setTimeout(close, 120));
    input.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowDown' && opts.length) { e.preventDefault(); if (list.hidden) { list.hidden = false; input.setAttribute('aria-expanded', 'true'); } setActive((active + 1) % opts.length); }
      else if (e.key === 'ArrowUp' && opts.length) { e.preventDefault(); setActive(active <= 0 ? opts.length - 1 : active - 1); }
      else if (e.key === 'Escape' && !list.hidden) { e.preventDefault(); close(); }
      else if (e.key === 'Enter' && active >= 0 && !list.hidden) { e.preventDefault(); choose(opts[active]); }
    });
    const form = h('form', { class: 'searchbar' + (big ? ' big' : ''), role: 'search', onsubmit: (e) => { e.preventDefault(); seq++; close(); onSubmit(input.value.trim()); } },
      h('span', { class: 'sb-icon', 'aria-hidden': 'true' }, '🔎'), input, h('button', { class: 'btn primary', type: 'submit' }, 'Suchen'), list);
    return { el: form, input };
  }

  // Parameter der Adresse <-> Anfrage an /api/browse/search
  function browseState(params) {
    const st = {};
    for (const k of Object.keys(BROWSE_KEYS)) { const v = params.get(k); if (v) st[k] = v; }
    st.ansicht = params.get('ansicht') === 'liste' ? 'liste' : 'kacheln';
    return st;
  }
  const browseHash = (st) => '#/stoebern?' + qs(Object.fromEntries(Object.entries(st).filter(([k, v]) => v && !(k === 'ansicht' && v === 'kacheln'))));
  const hasResultState = (st) => Object.keys(BROWSE_KEYS).some((k) => st[k]) || st.ansicht === 'liste';

  async function viewBrowse(box, params) {
    if (params.get('titel')) return viewTitle(box, params.get('titel'));
    const st = browseState(params);
    lastBrowseHash = location.hash || '#/stoebern';
    if (hasResultState(st)) return viewResults(box, st);
    return viewBrowseStart(box);
  }

  // Umschalter der Darstellung, wenn die Schule mehrere Altersstufen hat (z. B. Gymnasium mit Sekundarstufe I und II)
  function ageSwitch(onChange) {
    const groups = ageGroupsOf(state.me.school);
    if (groups.length < 2) return null;
    const cur = currentAge();
    return h('div', { class: 'age-switch', role: 'group', 'aria-label': 'Darstellung' },
      h('span', { class: 'as-label' }, 'Darstellung:'),
      groups.map((g) => h('button', { type: 'button', class: 'as-btn', 'aria-pressed': g.key === cur ? 'true' : 'false', title: `${g.label} (${g.grades})`,
        onclick: () => { if (g.key !== cur) { setAge(g.key); onChange(); } } }, h('span', { 'aria-hidden': 'true' }, g.icon), g.short)));
  }

  // ---- Startseite: Begrüßung, große Suche, Grundarten, Themen, Regale
  async function viewBrowseStart(box) {
    const d = await api('GET', '/api/browse?' + qs({ seed: Math.random().toString(36).slice(2, 10) }));
    const go = (st) => { location.hash = browseHash(st); };
    const sb = searchCombo({
      big: true, label: 'Titel, Person oder Thema suchen',
      placeholder: isLearner() ? byAge({ gs: 'Wonach suchst du? Pferde, Drachen …', gy: 'Titel, Autor/in, Thema oder ISBN' }, 'Wonach suchst du? Titel, Autorin, Thema …') : 'Titel, Person, Thema, ISBN …',
      onSubmit: (q) => go(q ? { q } : { sort: 'title' }),
      onPick: (kind, v) => go(kind === 'creator' ? { autor: v } : { thema: v }),
    });
    const school = state.me.school;
    const count = (t) => { const r = (d.types || []).find((x) => x.key === t); return r ? Number(r.n) : 0; };
    const typeBtns = MEDIA_TYPES.filter((t) => count(t) > 0).map((t, i) => h('a', { class: 'typebtn c' + (i % 8), href: browseHash({ typ: t, sort: 'title' }) },
      h('span', { class: 'tb-icon', 'aria-hidden': 'true' }, TYPE_ICON[t] || '📄'), h('span', { class: 'tb-label' }, TYPES_PL[t] || t), h('span', { class: 'tb-count' }, String(count(t)))));
    box.append(h('section', { class: 'browse-hero' },
      h('div', { class: 'bh-text' },
        school ? h('p', { class: 'bh-school' }, schoolLogo(school, 'small'), school.name) : null,
        h('h1', null, greeting()),
        h('p', { class: 'bh-lead' }, !isLearner() ? 'Was möchten Sie heute entdecken?'
          : byAge({ gs: 'Was möchtest du heute lesen, anschauen oder anhören?', gy: 'Recherchieren Sie im Bestand – nach Titel, Person, Thema oder ISBN.' }, 'Was möchtest du heute lesen, hören oder entdecken?')),
        sb.el,
        typeBtns.length ? h('div', { class: 'typebtns' }, typeBtns) : null,
        ageSwitch(() => renderRoute())),
      h('div', { class: 'bh-art', 'aria-hidden': 'true' }, ['s1', 's2', 's3', 's4'].map((c) => h('span', { class: 'bh-book ' + c })))));
    if (!d.shelves.length) {
      box.append(h('div', { class: 'card empty-card' }, h('span', { class: 'big-ic', 'aria-hidden': 'true' }, '📚'),
        h('p', null, 'Hier gibt es noch keine Bücher, Zeitschriften oder CDs.'), h('p', { class: 'muted' }, 'Sobald die Bibliothek Medien aufnimmt, erscheinen sie hier.')));
      return;
    }
    // Themen-Kacheln nur für Schlagwörter mit mindestens zwei Titeln (sonst füllen Einzelfälle die Fläche)
    const themes = (d.themes || []).filter((t) => Number(t.n) >= 2).slice(0, currentAge() === 'gs' ? 8 : 12);
    if (themes.length) {
      box.append(h('section', { class: 'themes', 'aria-label': 'Themen' },
        h('div', { class: 'shelf-head' }, h('h2', null, h('span', { class: 'sh-icon', 'aria-hidden': 'true' }, '✨'), 'Themen entdecken'),
          h('a', { class: 'btn small soft', href: browseHash({ sort: 'title' }) }, 'Alle Titel ›')),
        h('ul', { class: 'theme-tiles', role: 'list' }, themes.map((t) => h('li', null,
          h('a', { class: 'theme-tile c' + colorIndex(t.key), href: browseHash({ thema: t.label }) },
            h('span', { class: 'tt-icon', 'aria-hidden': 'true' }, themeIcon(t.label)), h('span', { class: 'tt-label' }, t.label), h('span', { class: 'tt-n' }, plural(t.n, 'Titel', 'Titel'))))))));
    }
    const icons = { new: '🆕', popular: '⭐', random: '🎲', subject: null };
    for (const s of d.shelves) {
      const more = s.id === 'subject' ? browseHash({ thema: s.subject }) : browseHash(SHELF_LINKS[s.id] || { sort: 'title' });
      box.append(shelfSection(s.title, s.items, more, s.id === 'subject' ? themeIcon(s.subject) : icons[s.id]));
    }
    if ((d.categories || []).length) {
      box.append(h('section', { class: 'cats', 'aria-label': 'Kategorien' }, h('h2', null, h('span', { class: 'sh-icon', 'aria-hidden': 'true' }, '🗂️'), 'Kategorien'),
        h('div', { class: 'chips' }, d.categories.map((c) => h('a', { class: 'chipbtn', href: browseHash({ kat: c.key }) }, c.key, h('span', { class: 'chip-n' }, String(c.n)))))));
    }
  }

  // ---- Ergebnisse mit Filtern am Rand
  async function viewResults(box, st0) {
    const st = { ...st0 };
    const head = h('div', { class: 'results-head' });
    const chipsBox = h('div', { class: 'active-filters', 'aria-live': 'polite' });
    const facetsBox = h('div', { class: 'facets-body' });
    const listBox = h('div', { class: 'results-list' });
    const aside = h('aside', { class: 'facets', 'aria-label': 'Filter' });
    let seq = 0;
    const update = (changes, push = false) => {
      Object.assign(st, changes);
      for (const k of Object.keys(st)) if (st[k] === '' || st[k] === null || st[k] === undefined) delete st[k];
      if (!('seite' in changes)) delete st.seite;
      const hash = browseHash(st);
      if (push) { location.hash = hash; return; }
      history.replaceState(null, '', hash);
      lastBrowseHash = hash;
      load();
    };
    const sb = searchCombo({
      value: st.q || '', label: 'Suche in den Ergebnissen',
      placeholder: du('Titel, Person oder Thema …', 'Titel, Person, Thema, ISBN …'),
      onSubmit: (q) => update({ q, sort: q ? '' : st.sort }),
      onPick: (kind, v) => update(kind === 'creator' ? { autor: v, q: '' } : { thema: v, q: '' }),
    });
    const filterBtn = h('button', { class: 'btn filter-toggle', type: 'button', 'aria-expanded': 'false', 'aria-controls': 'facets-panel',
      onclick: () => { const open = !aside.classList.contains('open'); aside.classList.toggle('open', open); filterBtn.setAttribute('aria-expanded', String(open)); } }, '⚙️ Filter');
    aside.id = 'facets-panel';
    aside.append(h('div', { class: 'facets-top' }, h('h2', null, 'Filter'), h('a', { class: 'btn small ghost', href: browseHash({ sort: 'title', ansicht: st.ansicht }) }, 'Zurücksetzen')), facetsBox);
    box.append(
      h('div', { class: 'results-top' }, h('a', { class: 'btn small soft', href: '#/stoebern' }, '‹ Stöbern'), sb.el),
      h('div', { class: 'results-layout' }, aside, h('div', { class: 'results-main' }, head, chipsBox, listBox)));

    function drawChips() {
      const items = [];
      const chip = (label, key) => items.push(h('button', { class: 'fchip', type: 'button', 'aria-label': `Filter entfernen: ${label}`, onclick: () => update({ [key]: '' }) }, label, h('span', { 'aria-hidden': 'true' }, ' ✕')));
      if (st.q) chip(`„${st.q}“`, 'q');
      if (st.typ) chip(TYPES_PL[st.typ] || st.typ, 'typ');
      if (st.thema) chip('Thema: ' + st.thema, 'thema');
      if (st.autor) chip('Person: ' + st.autor, 'autor');
      if (st.kat) chip('Kategorie: ' + st.kat, 'kat');
      if (st.sprache) chip('Sprache: ' + st.sprache, 'sprache');
      if (st.von || st.bis) items.push(h('button', { class: 'fchip', type: 'button', onclick: () => update({ von: '', bis: '' }) }, `Jahr ${st.von || '…'}–${st.bis || '…'}`, h('span', { 'aria-hidden': 'true' }, ' ✕')));
      if (st.schule) chip('Schule', 'schule');
      if (st.frei) chip('nur verfügbare', 'frei');
      fill(chipsBox, ...items);
    }

    function facetList(title, rows, key, labelOf, max = 8) {
      if (!rows || !rows.length) return null;
      const cur = String(st[key] || '').toLowerCase();
      const item = (r) => {
        const label = labelOf(r);
        const val = key === 'typ' || key === 'schule' ? r.key : label;
        const on = cur && (String(val).toLowerCase() === cur);
        return h('li', null, h('button', { type: 'button', class: 'facet' + (on ? ' on' : ''), 'aria-pressed': on ? 'true' : 'false', onclick: () => update({ [key]: on ? '' : val }) },
          key === 'thema' ? h('span', { class: 'f-ic', 'aria-hidden': 'true' }, themeIcon(label)) : null,
          h('span', { class: 'f-label' }, label), h('span', { class: 'f-n' }, String(r.n))));
      };
      const first = rows.slice(0, max).map(item);
      const rest = rows.slice(max);
      return h('section', { class: 'facet-sec' }, h('h3', null, title), h('ul', { class: 'facet-list' }, first),
        rest.length ? h('details', { class: 'facet-more' }, h('summary', null, `${rest.length} weitere`), h('ul', { class: 'facet-list' }, rest.map(item))) : null);
    }

    function drawFacets(f) {
      const yFrom = h('input', { type: 'number', min: '1000', max: '2999', inputmode: 'numeric', placeholder: f.years && f.years.min ? String(f.years.min) : 'von', value: st.von || '', 'aria-label': 'Erscheinungsjahr von' });
      const yTo = h('input', { type: 'number', min: '1000', max: '2999', inputmode: 'numeric', placeholder: f.years && f.years.max ? String(f.years.max) : 'bis', value: st.bis || '', 'aria-label': 'Erscheinungsjahr bis' });
      const avail = h('input', { type: 'checkbox', checked: !!st.frei, onchange: (e) => update({ frei: e.target.checked ? '1' : '' }) });
      fill(facetsBox, 
        h('label', { class: 'switch' }, avail, h('span', { class: 'sw-track', 'aria-hidden': 'true' }), h('span', null, 'Nur was gerade da ist')),
        facetList('Art', f.types, 'typ', (r) => TYPES_PL[r.key] || r.key, 5),
        facetList('Themen', f.subjects, 'thema', (r) => r.label, 10),
        facetList('Kategorien', f.categories, 'kat', (r) => r.key, 8),
        kidMode() ? null : facetList('Sprache', f.languages, 'sprache', (r) => r.label, 5),
        (f.schools || []).length > 1 ? facetList('Schule', f.schools, 'schule', (r) => r.label, 8) : null,
        kidMode() ? null : h('section', { class: 'facet-sec' }, h('h3', null, 'Erscheinungsjahr'),
          h('form', { class: 'yearrange', onsubmit: (e) => { e.preventDefault(); const ok = (v) => (/^\d{4}$/.test(v) ? v : ''); update({ von: ok(yFrom.value.trim()), bis: ok(yTo.value.trim()) }); } },
            yFrom, h('span', { 'aria-hidden': 'true' }, '–'), yTo, h('button', { class: 'btn small', type: 'submit' }, 'OK'))));
    }

    function drawHead(d) {
      const sorts = BROWSE_SORTS.filter(([k]) => (k !== 'relevance' || st.q) && !(k === 'year' && kidMode()))
        .map(([k, l]) => [k, kidMode() ? ({ relevance: 'Passt am besten', title: 'A bis Z', new: 'Ganz neu', popular: 'Beliebt' }[k] || l) : l]);
      const sortSel = select(sorts, d.sort, (v) => update({ sort: v }), { 'aria-label': 'Sortierung', class: 'sort-sel' });
      const viewBtn = (k, label, icon) => h('button', { type: 'button', class: 'seg-btn', 'aria-pressed': st.ansicht === k ? 'true' : 'false', onclick: () => update({ ansicht: k }) }, h('span', { 'aria-hidden': 'true' }, icon), ' ', label);
      const what = st.q ? `für „${st.q}“` : st.thema ? `zum Thema „${st.thema}“` : st.autor ? `von ${st.autor}` : '';
      fill(head, 
        h('div', { class: 'rh-title' }, filterBtn, h('h1', null, `${nf(d.total)} Titel`, what ? h('span', { class: 'rh-what' }, ' ' + what) : null)),
        h('div', { class: 'rh-tools' }, h('label', { class: 'inlinelabel' }, 'Sortieren:', sortSel),
          h('div', { class: 'seg', role: 'group', 'aria-label': 'Ansicht' }, viewBtn('kacheln', 'Kacheln', '▦'), viewBtn('liste', 'Liste', '☰'))));
    }

    function drawList(d) {
      clear(listBox);
      if (!d.items.length) {
        listBox.append(h('div', { class: 'card empty-card' }, h('span', { class: 'big-ic', 'aria-hidden': 'true' }, '🤔'),
          h('p', null, 'Dazu wurde nichts gefunden.'),
          h('p', { class: 'muted' }, du('Probier ein anderes Wort oder nimm einen Filter weg.', 'Versuchen Sie ein anderes Suchwort oder entfernen Sie einen Filter.'))));
        return;
      }
      const showSchool = state.me.settings.crossTenantCatalog || isAdmin();
      if (st.ansicht === 'liste') {
        listBox.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Titel'), h('th', null, 'Art'), showSchool ? h('th', null, 'Schule') : null, h('th', null, 'Verfügbarkeit'))),
          h('tbody', null, d.items.map((it) => {
            const av = availInfo(it);
            return h('tr', null,
              h('td', null, h('a', { class: 'media rowlink', href: titleHref(it.invNo) }, coverImg(it.coverId, it.itemType, 'thumb'),
                h('span', { class: 'media-text' }, h('strong', null, it.title), h('span', { class: 'sub' }, joinNice([it.creator, it.pubYear, it.category]))))),
              h('td', null, typeBadge(it.itemType)),
              showSchool ? h('td', null, it.schools > 1 ? `${it.tenantName} und ${it.schools - 1} weitere` : it.tenantName) : null,
              h('td', null, badge(av.long, av.cls === 'ok' ? 'ok' : av.cls === 'warn' ? 'warn' : '')));
          })))));
      } else {
        listBox.append(h('ul', { class: 'grid-cards', role: 'list' }, d.items.map((it) => h('li', null, bookCard(it)))));
      }
      listBox.append(pager(listBox, d.total, d.page, d.pageSize, (p) => { update({ seite: String(p) }); window.scrollTo(0, 0); }));
    }

    async function load() {
      const my = ++seq;
      drawChips();
      listBox.classList.add('busy');
      const query = {};
      for (const [k, apiKey] of Object.entries(BROWSE_KEYS)) if (st[k]) query[apiKey] = st[k];
      if (st.sort === 'random' && !st.mix) query.seed = Math.random().toString(36).slice(2, 10);
      try {
        const d = await api('GET', '/api/browse/search?' + qs(query));
        if (my !== seq) return;
        drawHead(d); drawFacets(d.facets || {}); drawList(d);
      } catch (e) { if (my === seq) { clear(listBox); listBox.append(errorBox(e)); } }
      finally { if (my === seq) listBox.classList.remove('busy'); }
    }
    await load();
  }

  // ---- Titelseite: großes Cover, Klappentext, Schlagwörter, Verfügbarkeit je Standort, ähnliche Titel
  async function viewTitle(box, inv) {
    let it;
    try { it = await api('GET', '/api/catalog/' + encodeURIComponent(inv)); }
    catch (e) {
      box.append(h('div', { class: 'card empty-card' }, h('span', { class: 'big-ic', 'aria-hidden': 'true' }, '🙈'), h('p', null, e.message), h('a', { class: 'btn primary', href: '#/stoebern' }, 'Zum Stöbern')));
      return;
    }
    const similarP = api('GET', '/api/browse/similar/' + encodeURIComponent(inv)).catch(() => ({ items: [] }));
    const showSchool = state.me.settings.crossTenantCatalog || isAdmin();
    const rerender = () => renderRoute();
    const back = h('button', { class: 'btn small soft', type: 'button', onclick: () => { if (lastBrowseHash) history.back(); else location.hash = '#/stoebern'; } }, '‹ Zurück');

    // Verfügbarkeit: dieses Exemplar und – bei mehreren – alle Exemplare im sichtbaren Bereich
    const total = it.copyTotal || 1;
    const avail = it.copyAvailable ?? (it.loaned || it.loanable === false ? 0 : 1);
    let banner;
    if (it.loanable === false && total <= 1) banner = h('div', { class: 'avail-banner none' }, h('strong', null, '📍 Nur zum Lesen vor Ort'), h('span', null, 'Dieses Medium wird nicht ausgeliehen.'));
    else if (avail > 0) banner = h('div', { class: 'avail-banner ok' }, h('strong', null, total > 1 ? `✓ ${avail} von ${total} Exemplaren da` : '✓ Ist da'), h('span', null, it.location ? 'Standort: ' + it.location : du('Frag in der Bibliothek nach.', 'Fragen Sie in der Bibliothek nach.')));
    else banner = h('div', { class: 'avail-banner warn' }, h('strong', null, total > 1 ? '⏳ Alle Exemplare ausgeliehen' : '⏳ Gerade ausgeliehen'), h('span', null, it.dueDate ? 'Voraussichtlich zurück ab ' + fmtDate(it.dueDate) : du('Du kannst es vormerken.', 'Sie können es vormerken.')));
    if (it.loanedByMe) banner = h('div', { class: 'avail-banner mine' }, h('strong', null, du('🎒 Das hast du gerade ausgeliehen', '🎒 Von Ihnen ausgeliehen')), h('span', null, it.dueDate ? 'Rückgabe bis ' + fmtDate(it.dueDate) : ''));

    const actions = [];
    const canReserve = !it.loanedByMe && !it.reservedByMe && it.loanable !== false;
    if (canReserve && isGuest()) {
      actions.push(h('button', { class: 'btn primary big', type: 'button', onclick: () => loginDialog(du('Melde dich an, dann kannst du den Titel vormerken.', 'Melden Sie sich an, dann können Sie den Titel vormerken.')) },
        h('span', { 'aria-hidden': 'true' }, '🔐 '), 'Anmelden und vormerken'));
    } else if (canReserve) {
      actions.push(h('button', { class: 'btn primary big', type: 'button', onclick: async (ev) => {
        const b = ev.currentTarget; b.disabled = true;
        try { await api('POST', '/api/reservations', { invNo: it.invNo }); toast(du('Gemerkt! Du bekommst Bescheid, wenn es für dich bereitliegt.', 'Vormerkung gespeichert.')); rerender(); }
        catch (e) { toast(e.message, true); b.disabled = false; }
      } }, it.loaned ? '🔖 Vormerken' : '🔖 Zurücklegen lassen'));
    }
    if (it.reservedByMe) actions.push(h('span', { class: 'badge ok big' }, du('🔖 Von dir vorgemerkt', '🔖 Von Ihnen vorgemerkt')));
    if (can('bookings.create') && it.bookable) actions.push(h('a', { class: 'btn', href: '#/kalender?' + qs({ inv: it.invNo }) }, '📅 Im Kalender reservieren'));

    const subjects = Array.isArray(it.subjectList) ? it.subjectList : [];
    const facts = joinNice([it.pubYear, it.publisher, it.pages ? (/^\d+$/.test(it.pages) ? it.pages + ' Seiten' : it.pages) : null, it.language]);
    const kv = h('dl', { class: 'kv' }, kvRows([
      ['ISBN', it.isbn], ['ISSN', it.issn], ['EAN', it.ean],
      ['Reihe', it.series ? h('a', { href: browseHash({ q: it.series }) }, it.series) : null],
      ['Auflage', it.edition],
      ['Kategorie', it.category ? h('a', { href: browseHash({ kat: it.category }) }, it.category) : null],
      ['Standort', it.location],
      showSchool ? ['Schule', it.tenantName] : null,
      ['Inventarnummer', h('span', { class: 'mono' }, it.invNo)],
      ['Status', statusBadge(it)],
      it.reservationCount > 0 ? ['Vormerkungen', String(it.reservationCount)] : null,
    ].filter(Boolean)));

    // Exemplare je Schule und Standort (eine Zeile je Ort, auch bei Klassensätzen)
    const groups = Array.isArray(it.copyGroups) ? it.copyGroups : [];
    const groupState = (g) => {
      if (g.available > 0) return badge(g.total > 1 ? `${g.available} von ${g.total} da` : 'da', 'ok');
      if (g.loaned > 0) return badge(`ausgeliehen, zurück ab ${fmtDate(g.nextDue)}`, 'warn');
      return badge('vor Ort');
    };
    const copies = groups.length > 1 || (groups.length === 1 && groups[0].total > 1) ? h('section', { class: 'card copies' },
      h('h2', null, `Wo steht es? (${it.copyTotal} Exemplare)`),
      h('ul', { class: 'copylist', role: 'list' }, groups.map((g) => h('li', null,
        h('span', { class: 'cl-where' }, showSchool ? h('strong', null, g.tenantName) : null, showSchool ? ' · ' : null, g.location || 'ohne Standortangabe'),
        groupState(g))))) : null;

    box.append(h('nav', { class: 'crumbs', 'aria-label': 'Navigation' }, back),
      h('article', { class: 'titlepage' },
        h('div', { class: 'tp-cover' }, coverImg(it.coverId, it.itemType, 'hero')),
        h('div', { class: 'tp-main' },
          h('div', { class: 'tp-kicker' }, typeBadge(it.itemType), it.category ? badge(it.category) : null),
          h('h1', { class: 'tp-title' }, it.title),
          it.creator ? h('p', { class: 'tp-creator' }, (CREATOR_LABEL[it.itemType] || 'von') + ': ', h('a', { href: browseHash({ autor: it.creator }) }, it.creator)) : null,
          facts ? h('p', { class: 'tp-facts' }, facts) : null,
          banner,
          actions.length ? h('div', { class: 'tp-actions' }, actions) : null,
          h('section', { class: 'tp-blurb' }, h('h2', null, 'Worum geht es?'),
            it.description ? h('p', { class: 'desc' }, it.description) : h('p', { class: 'muted' }, 'Zu diesem Titel gibt es noch keinen Klappentext.')),
          subjects.length ? h('section', { class: 'tp-subjects' }, h('h2', null, 'Themen'),
            h('ul', { class: 'chips', role: 'list' }, subjects.map((s) => h('li', null, h('a', { class: 'chipbtn theme c' + colorIndex(s.toLowerCase()), href: browseHash({ thema: s }) },
              h('span', { 'aria-hidden': 'true' }, themeIcon(s) + ' '), s))))) : null,
          h('details', { class: 'tp-details', open: currentAge() === 'gy' }, h('summary', null, 'Alle Angaben'), kv))));
    if (copies) box.append(copies); // append(null) würde den Text „null“ einfügen
    const sim = await similarP;
    if (sim.items && sim.items.length) box.append(shelfSection(du('Das könnte dir auch gefallen', 'Ähnliche Titel'), sim.items, null, '💡'));
  }

  // ------------------------------------------------------------------ Kalender (Geräte und Medien reservieren)
  const DOW = ['So', 'Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa'];
  const isoToDate = (iso) => { const [y, m, d] = iso.split('-').map(Number); return new Date(Date.UTC(y, m - 1, d, 12)); };
  const addDays = (iso, n) => { const d = isoToDate(iso); d.setUTCDate(d.getUTCDate() + n); return d.toISOString().slice(0, 10); };
  const dowOf = (iso) => isoToDate(iso).getUTCDay();
  const mondayOf = (iso) => addDays(iso, -((dowOf(iso) + 6) % 7));
  const fmtDay = (iso) => `${DOW[dowOf(iso)]}, ${fmtDate(iso)}`;
  const hm2min = (s) => { const [a, b] = String(s).split(':').map(Number); return a * 60 + (b || 0); };
  const min2hm = (m) => `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
  const nowMinutes = () => { const d = new Date(); return d.getHours() * 60 + d.getMinutes(); };

  function bookingGrid() {
    const c = state.me.settings.booking;
    const start = hm2min(c.dayStart);
    const end = hm2min(c.dayEnd);
    const slot = c.slotMinutes;
    const slots = [];
    for (let m = start; m + slot <= end; m += slot) slots.push(m);
    return { start, end, slot, slots, maxHours: c.maxHours, maxAdvance: c.maxAdvanceDays };
  }
  // Erster noch nicht beendeter Zeitabschnitt (für heute) bzw. der erste des Tages
  function firstUsableSlot(g, date) {
    if (!g.slots.length) return g.start;
    if (date !== todayIso()) return g.slots[0];
    const now = nowMinutes();
    return g.slots.find((m) => m + g.slot > now) ?? g.slots[g.slots.length - 1];
  }
  const slotIsPast = (g, date, m) => date < todayIso() || (date === todayIso() && m + g.slot <= nowMinutes());
  // Ein Gerät mit offener Ausleihe ist bis zur Rückgabe (und für heute und früher) nicht buchbar – wie in der Server-Prüfung.
  const groupsOf = (items) => [...new Map(items.filter((i) => i.itemGroupId).map((i) => [String(i.itemGroupId), i.itemGroupName])).entries()].sort((a, b) => a[1].localeCompare(b[1], 'de'));
  const itemBlockedOn = (it, date) => !!it.loanedUntil && (String(it.loanedUntil).slice(0, 10) >= date || date <= todayIso());

  // Dialog „Neue Reservierung“ (mehrere Medien zugleich möglich)
  function bookingDialog(pre, items, onSaved, sets = []) {
    const g = bookingGrid();
    if (!g.slots.length) { toast('Der Kalender ist nicht eingerichtet (keine Zeitabschnitte).', true); return; }
    const chosen = new Set(pre.invNos || []);
    const chosenSets = new Set((pre.setIds || []).map(String));
    const today = todayIso();
    const date0 = pre.date || today;
    const s0 = pre.start ?? firstUsableSlot(g, date0);
    const e0 = pre.end ?? Math.min(s0 + g.slot, g.end);
    const date = h('input', { type: 'date', value: date0, min: today, max: addDays(today, g.maxAdvance) });
    const endOpts = g.slots.map((m) => [String(m + g.slot), min2hm(m + g.slot)]);
    const endSel = select(endOpts, String(endOpts.some(([v]) => v === String(e0)) ? e0 : g.slots[0] + g.slot), null);
    const startSel = select(g.slots.map((m) => [String(m), min2hm(m)]), String(g.slots.includes(s0) ? s0 : g.slots[0]), () => {
      const s = Number(startSel.value);
      if (Number(endSel.value) <= s) endSel.value = String(Math.min(s + g.slot, g.end));
    });
    const purpose = h('input', { type: 'text', maxlength: '200', placeholder: 'z. B. Klasse 7a, Recherche im Fach Geschichte' });
    // --- Sets (ganze Gruppen, z. B. Tablet-Koffer): Verfügbarkeit zum gewählten Termin wird live geprüft
    const partialCb = h('input', { type: 'checkbox' });
    const setList = h('div', { class: 'picklist setlist', role: 'group', 'aria-label': 'Sets' });
    const setInfo = h('div', { class: 'setinfo', 'aria-live': 'polite' });
    let setSeq = 0;
    const checkSets = debounce(async () => {
      const my = ++setSeq;
      clear(setInfo);
      if (!chosenSets.size) return;
      const st = Number(startSel.value);
      const en = Number(endSel.value);
      const res = await Promise.all([...chosenSets].map(async (id) => {
        try { return { id, d: await api('GET', '/api/bookings/set-check?' + qs({ setId: id, date: date.value, start: min2hm(st), end: min2hm(en) })) }; } catch (e) { return { id, err: e.message }; }
      }));
      if (my !== setSeq) return;
      clear(setInfo);
      res.forEach((r) => {
        if (r.err) { setInfo.append(h('div', { class: 'setres bad' }, r.err)); return; }
        const d = r.d;
        const kind = d.available === d.total ? 'ok' : d.available === 0 ? 'bad' : 'warn';
        const missing = d.members.filter((m) => !m.ok);
        setInfo.append(h('div', { class: 'setres ' + kind },
          h('strong', null, d.set.name), ': ', `${d.available} von ${d.total} Medien frei`,
          missing.length ? h('details', null, h('summary', null, `${missing.length} nicht verfügbar`), h('ul', { class: 'plainlist' }, missing.slice(0, 40).map((m) => h('li', null, h('span', { class: 'mono sub inl' }, m.invNo), ' ', m.title, ' – ', m.reason)))) : null));
      });
    }, 200);
    function drawSets() {
      clear(setList);
      sets.forEach((s) => setList.append(h('label', { class: 'pick' },
        h('input', { type: 'checkbox', checked: chosenSets.has(String(s.id)), onchange: (e) => { if (e.target.checked) chosenSets.add(String(s.id)); else chosenSets.delete(String(s.id)); upd(); checkSets(); } }),
        h('span', { class: 'pick-main' }, h('strong', null, s.name), h('small', { class: 'sub' }, joinNice([s.code, plural(s.memberCount, 'Medium', 'Medien') + (s.memberCount > s.activeCount ? ` (${s.memberCount - s.activeCount} nicht aktiv)` : ''), s.description]))))));
    }
    const filter = h('input', { type: 'search', placeholder: 'Medium suchen …', 'aria-label': 'Medium suchen', autocomplete: 'off', oninput: () => drawList() });
    const present = [...new Set(items.map((i) => i.itemType))];
    const typeSel = select([['', 'Alle Grundarten'], ...present.map((t) => [t, TYPES_PL[t] || t])], '', () => drawList(), { 'aria-label': 'Grundart' });
    const groupOpts = groupsOf(items);
    const groupSel = groupOpts.length ? select([['', 'Alle Gruppen'], ...groupOpts], pre.group || '', () => drawList(), { 'aria-label': 'Gruppe' }) : null;
    const list = h('div', { class: 'picklist', role: 'group', 'aria-label': 'Medien' });
    const count = h('span', { class: 'muted' });
    const upd = () => { count.textContent = [chosen.size ? plural(chosen.size, 'Medium', 'Medien') : '', chosenSets.size ? plural(chosenSets.size, 'Set', 'Sets') : ''].filter(Boolean).join(', ') + (chosen.size || chosenSets.size ? ' ausgewählt' : 'Nichts ausgewählt'); };
    const shownItems = () => {
      const q = filter.value.trim().toLowerCase();
      return items.filter((it) => (!typeSel.value || it.itemType === typeSel.value) && (!groupSel || !groupSel.value || String(it.itemGroupId) === groupSel.value) && (!q || [it.title, it.invNo, it.category, it.location, it.itemGroupName].join(' ').toLowerCase().includes(q)));
    };
    const selAllBtn = h('button', { class: 'btn small', type: 'button', title: 'Wählt alle angezeigten Medien aus, die nicht ausgeliehen sind.', onclick: () => { shownItems().filter((it) => !it.loanedUntil).forEach((it) => chosen.add(it.invNo)); drawList(); upd(); } }, 'Alle angezeigten wählen');
    const clearBtn = h('button', { class: 'btn small', type: 'button', onclick: () => { chosen.clear(); drawList(); upd(); } }, 'Auswahl leeren');
    function drawList() {
      clear(list);
      const shown = shownItems();
      if (!shown.length) list.append(emptyBox('Keine reservierbaren Medien gefunden.'));
      shown.forEach((it) => list.append(h('label', { class: 'pick' },
        h('input', { type: 'checkbox', checked: chosen.has(it.invNo), onchange: (e) => { if (e.target.checked) chosen.add(it.invNo); else chosen.delete(it.invNo); upd(); } }),
        h('span', { class: 'pick-main' }, h('strong', null, it.title), h('small', { class: 'sub' }, joinNice([it.invNo, it.category, it.location, it.itemGroupName]))),
        it.loanedUntil ? badge('ausgeliehen bis ' + fmtDate(it.loanedUntil), 'warn') : null)));
    }
    drawList(); drawSets(); upd();
    date.addEventListener('change', checkSets);
    startSel.addEventListener('change', checkSets);
    endSel.addEventListener('change', checkSets);
    if (chosenSets.size) checkSets();
    modal({
      title: 'Neue Reservierung', wide: true,
      body: h('div', { class: 'form-grid' },
        field('Datum', date, `Bis zu ${g.maxAdvance} Tage im Voraus.`),
        h('div', { class: 'field' }, h('label', null, 'Zeit'), h('div', { class: 'timerow' }, startSel, h('span', null, 'bis'), endSel), h('div', { class: 'hint' }, `${g.slot}-Minuten-Raster, höchstens ${g.maxHours} Stunden.`)),
        field('Zweck (optional)', purpose, null, 'full'),
        sets.length ? h('div', { class: 'field full' }, h('label', null, 'Sets (ganze Gruppen, z. B. Tablet-Koffer)'), setList, setInfo,
          h('label', { class: 'check' }, partialCb, 'Auch reservieren, wenn nicht alle Medien eines Sets frei sind (belegte Medien werden ausgelassen)')) : null,
        h('div', { class: 'field full' }, h('label', null, 'Einzelne Medien / Geräte'), h('div', { class: 'toolbar' }, filter, typeSel, groupSel, selAllBtn, clearBtn, count), list)),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Reservieren', kind: 'primary',
        onClick: async (x) => {
          if (!chosen.size && !chosenSets.size) throw new Error('Bitte mindestens ein Medium oder ein Set auswählen.');
          const body = { date: date.value, start: min2hm(Number(startSel.value)), end: min2hm(Number(endSel.value)), purpose: purpose.value, partial: partialCb.checked };
          if (chosen.size) body.invNos = [...chosen];
          if (chosenSets.size) body.setIds = [...chosenSets].map(Number);
          let r;
          try { r = await api('POST', '/api/bookings', body); } catch (e) {
            if (e.code === 'setconflict' && !partialCb.checked) throw new Error(e.message + ' (Oder aktivieren Sie die Option, nicht verfügbare Medien auszulassen.)');
            throw e;
          }
          const skipped = Array.isArray(r.skipped) ? r.skipped.length : 0;
          toast((r.count === 1 ? 'Reservierung gespeichert.' : `${r.count} Reservierungen gespeichert.`) + (skipped ? ` ${skipped} nicht verfügbare Medien wurden ausgelassen.` : ''), false);
          x.close(); if (onSaved) onSaved(r);
        },
      }],
    });
  }

  async function cancelBooking(id, all) {
    await api('DELETE', `/api/bookings/${id}` + (all ? '?all=1' : ''), {});
    toast(all ? 'Reservierung(en) storniert.' : 'Reservierung storniert.');
  }

  async function viewCalendar(box, params) {
    const g = bookingGrid();
    const bi = await api('GET', '/api/bookings/items');
    const items = bi.items;
    const sets = bi.sets || [];
    const today = todayIso();
    const st = { tab: 'day', date: today, week: mondayOf(today), weekInv: '', type: '', group: '', q: '', seq: 0 };
    const preInv = (params.get('inv') || '').toUpperCase();
    const preSet = (params.get('set') || '').replace(/[^0-9]/g, '');
    if (preInv) { st.tab = 'week'; st.weekInv = preInv; }
    const tabs = h('div', { class: 'tabs', role: 'tablist' });
    const bar = h('div', { class: 'toolbar' });
    const out = h('div');
    box.append(h('h1', null, 'Kalender & Reservierung'),
      h('p', { class: 'muted' }, 'Geräte und Medien für einen Tag stundenweise reservieren. Für mehrere Tage nutzen Sie die Ausleihe. Reservierte Geräte können in dieser Zeit von anderen nicht ausgeliehen werden.'),
      tabs, bar, out);

    function drawTabs() {
      clear(tabs);
      [['day', 'Tag'], ['week', 'Woche'], ['mine', 'Meine Reservierungen']].forEach(([id, label]) =>
        tabs.append(h('button', { type: 'button', role: 'tab', 'aria-selected': st.tab === id ? 'true' : 'false', onclick: () => { st.tab = id; render(); } }, label)));
    }
    const newBtn = (pre) => h('button', { class: 'btn primary', type: 'button', onclick: () => bookingDialog(pre || { date: st.tab === 'day' ? st.date : undefined }, items, render, sets) }, '+ Neue Reservierung');
    const present = [...new Set(items.map((i) => i.itemType))];
    const groupsPresent = [...new Map([...groupsOf(items), ...sets.map((x) => [String(x.id), x.name])]).entries()].sort((a, b) => a[1].localeCompare(b[1], 'de'));
    const groupBtn = () => h('button', { class: 'btn', type: 'button', title: 'Reserviert die ganze Gruppe, soweit die Medien nicht ausgeliehen oder anderweitig reserviert sind.', onclick: () => {
      const wholeSet = sets.find((x) => String(x.id) === st.group);
      if (wholeSet) { bookingDialog({ setIds: [String(wholeSet.id)], date: st.date }, items, render, sets); return; }
      const inv = visibleItems().filter((it) => !itemBlockedOn(it, st.date)).map((it) => it.invNo);
      bookingDialog({ invNos: inv, date: st.date, group: st.group }, items, render, sets);
    } }, 'Ganze Gruppe reservieren');
    const legend = () => h('div', { class: 'legend' },
      h('span', null, h('i', { class: 'sw free' }), 'frei'), h('span', null, h('i', { class: 'sw booked' }), 'reserviert'),
      h('span', null, h('i', { class: 'sw mine' }), 'von mir'), h('span', null, h('i', { class: 'sw off' }), 'nicht reservierbar (vorbei / ausgeliehen)'));

    function bookingInfo(b, all) {
      const same = all.filter((x) => x.groupId === b.groupId);
      const canCancel = b.mine || !!st.canManage;
      const actions = [{ label: 'Schließen', onClick: (x) => x.close() }];
      if (canCancel && same.length > 1) actions.push({ label: `Ganzen Vorgang stornieren (${same.length} Medien)`, kind: 'danger', onClick: async (x) => { await cancelBooking(b.id, true); x.close(); render(); } });
      if (canCancel) actions.push({ label: 'Stornieren', kind: 'danger', onClick: async (x) => { await cancelBooking(b.id, false); x.close(); render(); } });
      modal({
        title: b.title,
        body: h('dl', { class: 'kv' }, kvRows([['Inventarnummer', h('span', { class: 'mono' }, b.invNo)], ['Datum', fmtDay(b.day)], ['Zeit', `${b.startTime} – ${b.endTime} Uhr`],
          ['Reserviert von', b.mine ? b.userLabel + ' (Sie)' : b.userLabel], ['Zweck', b.purpose], b.itemGroupName ? ['Set', b.itemGroupName] : null, same.length > 1 ? ['Im selben Vorgang', `${same.length} Medien`] : null].filter(Boolean))),
        actions,
      });
    }
    const prep = (rows) => rows.map((b) => { let e = hm2min(b.endTime); const s = hm2min(b.startTime); if (e <= s) e = 24 * 60; return Object.assign({}, b, { s, e }); });
    const visibleItems = () => {
      const q = st.q.trim().toLowerCase();
      return items.filter((it) => (!st.type || it.itemType === st.type) && (!st.group || String(it.itemGroupId) === st.group) && (!q || [it.title, it.invNo, it.category, it.location, it.itemGroupName].join(' ').toLowerCase().includes(q)));
    };
    const freeCell = (it, date, m, cls) => {
      const open = () => bookingDialog({ invNos: [it.invNo], date, start: m, end: Math.min(m + g.slot, g.end) }, items, render, sets);
      return h('td', { class: 'slot free' + cls, tabindex: '0', role: 'button', 'aria-label': `${it.title}, ${fmtDate(date)} ${min2hm(m)} Uhr frei – reservieren`, title: `${min2hm(m)} frei – klicken zum Reservieren`, onclick: open, onkeydown: (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); open(); } } });
    };
    const offCell = (cls, why) => h('td', { class: 'slot off' + cls, title: why || null });
    const setFreeCell = (set, date, m, cls) => {
      const open = () => bookingDialog({ setIds: [String(set.id)], date, start: m, end: Math.min(m + g.slot, g.end) }, items, render, sets);
      return h('td', { class: 'slot free' + cls, tabindex: '0', role: 'button', 'aria-label': `Set ${set.name}, ${fmtDate(date)} ${min2hm(m)} Uhr – reservieren`, title: `${min2hm(m)} – klicken, um das Set zu reservieren`, onclick: open,
        onkeydown: (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); open(); } } });
    };
    // Eine Zeile je Vorgang: ein Set mit 16 Geräten erscheint einmal, nicht 16-mal
    const oneBookingPerProcess = (list) => { const seen = new Set(); return list.filter((b) => { if (seen.has(b.groupId)) return false; seen.add(b.groupId); return true; }); };
    const visibleSets = () => {
      const q = st.q.trim().toLowerCase();
      return sets.filter((x) => (!st.type || x.itemType === st.type) && (!st.group || String(x.id) === st.group) && (!q || [x.name, x.code, x.description].join(' ').toLowerCase().includes(q)));
    };
    const bookedCell = (b, all, attrs) => h('td', Object.assign({ class: 'slot booked' + (b.mine ? ' mine' : ''), tabindex: '0', role: 'button', title: `${b.startTime}–${b.endTime} ${b.userLabel}${b.purpose ? ': ' + b.purpose : ''}${b.itemGroupName ? ' [Set ' + b.itemGroupName + ']' : ''}`, onclick: () => bookingInfo(b, all), onkeydown: (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); bookingInfo(b, all); } } }, attrs),
      h('span', { class: 'bk' }, b.mine ? 'Ich' : b.userLabel, b.purpose ? h('small', null, b.purpose) : null));

    async function renderDay() {
      const my = ++st.seq;
      const fIn = h('input', { type: 'search', placeholder: 'Filtern …', value: st.q, 'aria-label': 'Filtern', autocomplete: 'off', oninput: debounce((e) => { st.q = e.target.value; st.refocus = true; render(); }, 250) });
      const dateIn = h('input', { type: 'date', value: st.date, 'aria-label': 'Tag', onchange: (e) => { if (e.target.value) { st.date = e.target.value; render(); } } });
      add(bar, [
        h('button', { class: 'btn', type: 'button', 'aria-label': 'Vorheriger Tag', onclick: () => { st.date = addDays(st.date, -1); render(); } }, '‹'), dateIn,
        h('button', { class: 'btn', type: 'button', 'aria-label': 'Nächster Tag', onclick: () => { st.date = addDays(st.date, 1); render(); } }, '›'),
        h('button', { class: 'btn', type: 'button', onclick: () => { st.date = todayIso(); render(); } }, 'Heute'),
        select([['', 'Alle Grundarten'], ...present.map((t) => [t, TYPES_PL[t] || t])], st.type, (v) => { st.type = v; render(); }, { 'aria-label': 'Grundart' }),
        groupsPresent.length ? select([['', 'Alle Gruppen'], ...groupsPresent], st.group, (v) => { st.group = v; render(); }, { 'aria-label': 'Gruppe' }) : null,
        fIn, newBtn(), st.group ? groupBtn() : null]);
      if (st.refocus) { st.refocus = false; fIn.focus(); fIn.setSelectionRange(fIn.value.length, fIn.value.length); }
      const d = await api('GET', '/api/bookings?' + qs({ from: st.date, to: st.date }));
      if (my !== st.seq) return;
      st.canManage = d.canManage;
      const rows = prep(d.bookings);
      const byInv = new Map();
      rows.forEach((b) => { if (!byInv.has(b.invNo)) byInv.set(b.invNo, []); byInv.get(b.invNo).push(b); });
      const list = visibleItems();
      out.append(h('h2', null, fmtDay(st.date)), legend());
      const setList = visibleSets();
      if (!list.length && !setList.length) { out.append(h('div', { class: 'card' }, emptyBox(items.length || sets.length ? 'Keine Medien für diesen Filter.' : 'Es sind noch keine Geräte oder Medien für den Kalender freigegeben (im Bestand: „Reservierbar“).'))); return; }
      const shown = list.slice(0, 150);
      const head = h('tr', null, h('th', { class: 'rowhead' }, 'Medium / Gerät'));
      for (let i = 0; i < g.slots.length;) {
        const hour = Math.floor(g.slots[i] / 60); let n = 1;
        while (i + n < g.slots.length && Math.floor(g.slots[i + n] / 60) === hour) n++;
        head.append(h('th', { class: 'hour', colspan: n }, min2hm(g.slots[i]))); i += n;
      }
      const body = shown.map((it) => {
        const bl = itemBlockedOn(it, st.date);
        const tr = h('tr', null, h('th', { class: 'rowhead', scope: 'row' }, h('div', { class: 'rh-title' }, it.title), h('small', { class: 'sub' }, joinNice([it.invNo, it.location, it.itemGroupName])),
          bl ? h('small', { class: 'sub warnnote' }, 'ausgeliehen bis ' + fmtDate(it.loanedUntil)) : null));
        const mine = byInv.get(it.invNo) || [];
        for (let i = 0; i < g.slots.length;) {
          const m = g.slots[i];
          const hs = m % 60 === 0 ? ' hs' : '';
          const b = mine.find((x) => x.s < m + g.slot && x.e > m);
          if (b) {
            let n = 1; while (i + n < g.slots.length && g.slots[i + n] < b.e) n++;
            tr.append(bookedCell(b, rows, { colspan: n })); i += n; continue;
          }
          tr.append(slotIsPast(g, st.date, m) ? offCell(hs, 'vorbei') : bl ? offCell(hs, 'ausgeliehen bis ' + fmtDate(it.loanedUntil)) : freeCell(it, st.date, m, hs));
          i++;
        }
        return tr;
      });
      const setBody = setList.map((x) => {
        const tr = h('tr', { class: 'setrow' }, h('th', { class: 'rowhead', scope: 'row' }, h('div', { class: 'rh-title' }, '📦 ' + x.name), h('small', { class: 'sub' }, joinNice(['Set', x.code, `${x.memberCount} Medien`]))));
        const mine = oneBookingPerProcess(rows.filter((b) => String(b.itemGroupId) === String(x.id)));
        for (let i = 0; i < g.slots.length;) {
          const m = g.slots[i];
          const hs = m % 60 === 0 ? ' hs' : '';
          const b = mine.find((y) => y.s < m + g.slot && y.e > m);
          if (b) {
            let n = 1; while (i + n < g.slots.length && g.slots[i + n] < b.e) n++;
            tr.append(bookedCell(b, rows, { colspan: n })); i += n; continue;
          }
          tr.append(slotIsPast(g, st.date, m) ? offCell(hs, 'vorbei') : setFreeCell(x, st.date, m, hs));
          i++;
        }
        return tr;
      });
      out.append(h('div', { class: 'table-wrap cal-wrap' }, h('table', { class: 'cal' + (g.slots.length > 24 ? ' dense' : '') }, h('thead', null, head), h('tbody', null, [...setBody, ...body]))));
      if (list.length > shown.length) out.append(h('p', { class: 'muted' }, `Es werden ${shown.length} von ${list.length} Medien angezeigt. Bitte filtern Sie die Liste.`));
    }

    async function renderWeek() {
      const my = ++st.seq;
      const targets = [...sets.map((x) => ({ key: 'set:' + x.id, label: 'Set: ' + x.name, set: x })), ...items.map((it) => ({ key: it.invNo, label: `${it.title} (${it.invNo})`, item: it }))];
      if (targets.length && !targets.some((t) => t.key === st.weekInv)) st.weekInv = targets[0].key;
      const tg = targets.find((t) => t.key === st.weekInv) || null;
      const it = tg && tg.item ? tg.item : null;
      const days = [0, 1, 2, 3, 4, 5, 6].map((i) => addDays(st.week, i));
      const itemSel = select(targets.map((t) => [t.key, t.label]), st.weekInv, (v) => { st.weekInv = v; render(); }, { 'aria-label': 'Gerät / Medium / Set' });
      bar.append(
        h('button', { class: 'btn', type: 'button', 'aria-label': 'Vorherige Woche', onclick: () => { st.week = addDays(st.week, -7); render(); } }, '‹'),
        h('span', { class: 'weeklabel' }, `${fmtDate(days[0])} – ${fmtDate(days[6])}`),
        h('button', { class: 'btn', type: 'button', 'aria-label': 'Nächste Woche', onclick: () => { st.week = addDays(st.week, 7); render(); } }, '›'),
        h('button', { class: 'btn', type: 'button', onclick: () => { st.week = mondayOf(todayIso()); render(); } }, 'Diese Woche'),
        itemSel, newBtn(tg && tg.set ? { setIds: [String(tg.set.id)] } : { invNos: it ? [it.invNo] : [] }));
      if (!tg) { out.append(h('div', { class: 'card' }, emptyBox('Es sind noch keine Geräte oder Medien für den Kalender freigegeben (im Bestand: „Reservierbar“).'))); return; }
      const d = await api('GET', '/api/bookings?' + qs({ from: days[0], to: days[6] }));
      if (my !== st.seq) return;
      st.canManage = d.canManage;
      const allRows = prep(d.bookings);
      const rows = tg.set ? oneBookingPerProcess(allRows.filter((b) => String(b.itemGroupId) === String(tg.set.id))) : allRows.filter((b) => b.invNo === it.invNo);
      const head = h('tr', null, h('th', { class: 'rowhead' }, 'Zeit'), days.map((dd) => h('th', { class: 'hour' + (dd === todayIso() ? ' today' : '') }, fmtDay(dd))));
      const skip = new Array(7).fill(0);
      const body = g.slots.map((m, r) => {
        const tr = h('tr', null, h('th', { class: 'rowhead' + (m % 60 === 0 ? ' hs' : ''), scope: 'row' }, min2hm(m)));
        days.forEach((dd, c) => {
          if (skip[c] > 0) { skip[c]--; return; }
          const hs = m % 60 === 0 ? ' hs' : '';
          const b = rows.find((x) => x.day === dd && x.s < m + g.slot && x.e > m);
          if (b) {
            let n = 1; while (r + n < g.slots.length && g.slots[r + n] < b.e) n++;
            skip[c] = n - 1; tr.append(bookedCell(b, allRows, { rowspan: n })); return;
          }
          tr.append(slotIsPast(g, dd, m) ? offCell(hs, 'vorbei') : tg.set ? setFreeCell(tg.set, dd, m, hs) : itemBlockedOn(it, dd) ? offCell(hs, 'ausgeliehen bis ' + fmtDate(it.loanedUntil)) : freeCell(it, dd, m, hs));
        });
        return tr;
      });
      out.append(h('h2', null, tg.set ? tg.set.name : it.title), h('p', { class: 'muted' }, tg.set ? joinNice(['Set', tg.set.code, `${tg.set.memberCount} Medien`, tg.set.description]) : joinNice([it.invNo, it.location, it.loanedUntil ? 'ausgeliehen bis ' + fmtDate(it.loanedUntil) : ''])), legend(),
        h('div', { class: 'table-wrap cal-wrap' }, h('table', { class: 'cal week' }, h('thead', null, head), h('tbody', null, body))));
    }

    const setNamesOf = (gr) => { const n = [...new Set(gr.map((b) => b.itemGroupName).filter(Boolean))]; return n.length ? h('div', { class: 'sub' }, 'Set: ' + n.join(', ')) : null; };
    async function renderMine() {
      const my = ++st.seq;
      bar.append(newBtn());
      const d = await api('GET', '/api/bookings/mine');
      if (my !== st.seq) return;
      if (!d.bookings.length) { out.append(h('div', { class: 'card' }, emptyBox('Sie haben keine kommenden Reservierungen.'))); return; }
      const groups = new Map();
      d.bookings.forEach((b) => { if (!groups.has(b.groupId)) groups.set(b.groupId, []); groups.get(b.groupId).push(b); });
      out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, 'Datum'), h('th', null, 'Zeit'), h('th', null, 'Medien / Geräte'), h('th', null, 'Zweck'), h('th', null, ''))),
        h('tbody', null, [...groups.values()].map((gr) => {
          const first = gr[0];
          return h('tr', null,
            h('td', null, fmtDay(first.day)), h('td', null, `${first.startTime} – ${first.endTime}`),
            h('td', null, setNamesOf(gr), gr.map((b) => h('div', { class: 'mineitem' }, h('span', null, h('strong', null, b.title), ' ', h('span', { class: 'sub mono inl' }, b.invNo)),
              gr.length > 1 ? h('button', { class: 'btn ghost small', type: 'button', 'aria-label': 'Nur dieses Medium stornieren', title: 'Nur dieses Medium stornieren', onclick: async () => { try { await cancelBooking(b.id, false); render(); } catch (e) { toast(e.message, true); } } }, '×') : null))),
            h('td', null, first.purpose || ''),
            h('td', { class: 'actions' }, h('button', { class: 'btn small', type: 'button', onclick: async () => {
              if (!(await confirmBox('Reservierung stornieren', gr.length > 1 ? `Alle ${gr.length} Medien dieser Reservierung stornieren?` : `„${first.title}“ am ${fmtDate(first.day)} stornieren?`, 'Stornieren', true))) return;
              try { await cancelBooking(first.id, true); render(); } catch (e) { toast(e.message, true); }
            } }, gr.length > 1 ? 'Alle stornieren' : 'Stornieren')));
        })))));
    }

    async function render() {
      drawTabs(); clear(bar); clear(out);
      try {
        if (st.tab === 'day') await renderDay(); else if (st.tab === 'week') await renderWeek(); else await renderMine();
      } catch (e) { clear(out); out.append(errorBox(e)); }
    }
    await render();
    if (preInv || preSet) {
      history.replaceState(null, '', '#/kalender'); // Parameter verbrauchen, damit ein Neuladen den Dialog nicht erneut öffnet
      bookingDialog({ invNos: preInv ? [preInv] : [], setIds: preSet ? [preSet] : [] }, items, render, sets);
    }
  }

  // ------------------------------------------------------------------ Meine Ausleihen
  // ------------------------------------------------------------------ Meine Ausleihen („Mein Rucksack“): Karten mit Cover und Rückgabedatum
  const daysUntil = (iso) => { const [y, m, d] = String(iso).slice(0, 10).split('-').map(Number); const t = new Date(); return Math.round((Date.UTC(y, m - 1, d) - Date.UTC(t.getFullYear(), t.getMonth(), t.getDate())) / 86400000); };
  function dueBadge(due, overdue) {
    const n = daysUntil(due);
    if (overdue || n < 0) return badge(n < 0 ? `${-n} ${-n === 1 ? 'Tag' : 'Tage'} überfällig` : 'überfällig', 'bad');
    if (n === 0) return badge('heute zurückgeben', 'warn');
    if (n <= 3) return badge(`noch ${n} ${n === 1 ? 'Tag' : 'Tage'}`, 'warn');
    return badge(`bis ${fmtDate(due)}`, 'ok');
  }
  async function viewMine(box) {
    const d = await api('GET', '/api/my/loans');
    const reload = () => renderRoute();
    box.append(h('div', { class: 'pagehead' }, h('h1', null, du('🎒 Meine Ausleihen', 'Meine Ausleihen')),
      h('p', { class: 'muted' }, du('Hier siehst du, was du ausgeliehen und vorgemerkt hast.', 'Ihre Ausleihen, Vormerkungen und der Verlauf.'))));
    const renewAll = async (loans) => {
      let ok = 0; let last = null; const errs = [];
      for (const l of loans) { try { const r = await api('POST', `/api/my/loans/${l.id}/renew`, {}); ok++; last = r.dueDate; } catch (e) { errs.push(e.message); } }
      if (ok) toast(`${ok === 1 ? 'Verlängert' : ok + ' Medien verlängert'} bis ${fmtDate(last)}.` + (errs.length ? ` ${errs.length} konnten nicht verlängert werden.` : '')); else toast(errs[0] || 'Verlängern ist nicht möglich.', true);
      reload();
    };
    box.append(h('h2', null, 'Gerade ausgeliehen'));
    if (!d.open.length) box.append(h('div', { class: 'card empty-card' }, h('span', { class: 'big-ic', 'aria-hidden': 'true' }, '📭'),
      h('p', null, du('Du hast gerade nichts ausgeliehen.', 'Sie haben derzeit nichts ausgeliehen.')), h('a', { class: 'btn primary', href: '#/stoebern' }, 'Stöbern gehen')));
    else {
      // Ausleihen derselben Sammel-Ausleihe (z. B. ein Tablet-Koffer) erscheinen als eine Karte
      const cards = [];
      const byBatch = new Map();
      d.open.forEach((l) => {
        if (!l.batchId) { cards.push([l]); return; }
        if (!byBatch.has(l.batchId)) { const arr = []; byBatch.set(l.batchId, arr); cards.push(arr); }
        byBatch.get(l.batchId).push(l);
      });
      box.append(h('ul', { class: 'loancards', role: 'list' }, cards.map((loans) => {
        const first = loans[0];
        const due = loans.reduce((m, l) => (String(l.dueDate) < m ? String(l.dueDate) : m), String(first.dueDate));
        const renewable = loans.filter((l) => l.canRenew);
        const renewBtn = renewable.length ? h('button', { class: 'btn small', type: 'button', onclick: () => renewAll(renewable) },
          loans.length > 1 ? (renewable.length === loans.length ? 'Alle verlängern' : `${renewable.length} verlängern`) : 'Verlängern') : null;
        const many = loans.length > 1;
        return h('li', { class: 'loancard' + (loans.some((l) => l.overdue) ? ' overdue' : '') },
          coverImg(many ? null : first.coverId, first.itemType, 'med'),
          h('div', { class: 'lc-main' },
            h('strong', { class: 'lc-title' }, many ? (first.groupName || 'Sammel-Ausleihe') : first.title),
            h('span', { class: 'sub' }, many ? `${loans.length} Medien` : joinNice([first.creator, first.tenantName])),
            many ? h('details', { class: 'miniList' }, h('summary', null, 'Medien anzeigen'), h('ul', { class: 'plainlist' }, loans.map((l) => h('li', null, l.title, ' ', h('span', { class: 'mono sub inl' }, l.invNo))))) : h('span', { class: 'sub mono' }, first.invNo),
            h('div', { class: 'lc-foot' }, dueBadge(due, loans.some((l) => l.overdue)), renewBtn)));
      })));
    }
    box.append(h('h2', null, 'Vorgemerkt'));
    if (!d.reservations.length) box.append(h('div', { class: 'card empty-card small' }, h('p', null, du('Keine Vormerkungen. Auf der Seite eines Titels kannst du ihn vormerken.', 'Keine offenen Vormerkungen.'))));
    else box.append(h('ul', { class: 'loancards', role: 'list' }, d.reservations.map((r) => h('li', { class: 'loancard' },
      coverImg(r.coverId, r.itemType, 'med'),
      h('div', { class: 'lc-main' },
        h('a', { class: 'lc-title', href: titleHref(r.invNo) }, r.title),
        h('span', { class: 'sub' }, joinNice([r.creator, r.tenantName, 'seit ' + fmtDate(r.createdAt)])),
        h('div', { class: 'lc-foot' }, r.loaned ? badge('noch ausgeliehen', 'warn') : badge(du('liegt für dich bereit', 'liegt für Sie bereit'), 'ok'),
          h('button', { class: 'btn small ghost', type: 'button', onclick: async () => { try { await api('DELETE', '/api/reservations/' + r.id, {}); toast('Vormerkung gelöscht.'); reload(); } catch (e) { toast(e.message, true); } } }, 'Löschen')))))));
    box.append(h('details', { class: 'card history' }, h('summary', null, h('strong', null, `Früher ausgeliehen (${d.history.length})`)),
      !d.history.length ? emptyBox('Noch keine zurückgegebenen Medien.') : h('div', { class: 'table-wrap flat' }, h('table', { class: 'data compact' },
        h('thead', null, h('tr', null, h('th', null, 'Medium'), h('th', null, 'Ausgeliehen'), h('th', null, 'Zurückgegeben'))),
        h('tbody', null, d.history.map((l) => h('tr', null, h('td', null, h('a', { href: titleHref(l.invNo) }, l.title), h('span', { class: 'sub mono' }, l.invNo)), h('td', null, fmtDate(l.loanDate)), h('td', null, fmtDate(l.returnDate)))))))));
  }

  // ------------------------------------------------------------------ Übersicht
  // Aufbau: Schnellzugriffe -> "Das braucht Aufmerksamkeit" -> (Schulträger: Schulen) -> Heute + Bestand -> überfällige Ausleihen.
  // Jede Karte führt mit einem Klick zur passenden, bereits gefilterten Liste.
  async function viewDashboard(box) {
    const d = await api('GET', '/api/dashboard');
    const t = d.todo || {};
    const inv = d.inventory || { total: 0, available: 0, loaned: 0, overdue: 0, defect: 0 };
    const tl = d.today || { loans: 0, returns: 0, bookings: 0, nextBookings: [] };
    const pl = (n, one, many) => `${nf(n)} ${Number(n) === 1 ? one : many}`;
    const dateText = new Date().toLocaleDateString('de-DE', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
    box.append(h('div', { class: 'pagehead' }, h('h1', null, 'Übersicht'), h('p', { class: 'muted' }, `${d.scopeAll ? 'Alle Schulen' : d.scope} · ${dateText}`)));

    // 1) Schnellzugriffe: nur, was die Person darf
    const quick = [
      can('loans.manage') ? { icon: '📤', title: 'Ausleihe & Rückgabe', sub: 'Medien scannen und verbuchen', href: '#/ausleihe', primary: true } : null,
      can('items.view') ? { icon: '🔎', title: 'Medium nachschlagen', sub: 'Per Inventarnummer', href: '#/suche' } : null,
      can('bookings.create') ? { icon: '📅', title: 'Reservieren', sub: 'Tablets und Arbeitsmittel im Kalender', href: '#/kalender' } : null,
      can('reports.view') ? { icon: '📊', title: 'Statistik', sub: 'Auswertungen und Berichte', href: '#/statistik' } : null,
    ].filter(Boolean);
    if (quick.length) {
      box.append(h('nav', { class: 'quick', 'aria-label': 'Schnellzugriff' }, quick.map((q) => h('a', { class: 'quick-item' + (q.primary ? ' primary' : ''), href: q.href },
        h('span', { class: 'qi', 'aria-hidden': 'true' }, q.icon), h('span', { class: 'qt' }, h('strong', null, q.title), h('small', null, q.sub))))));
    }

    // 2) Aufmerksamkeit: nur Dinge, die gerade etwas zu tun machen
    const todo = [
      t.overdue > 0 ? { kind: 'bad', icon: '⏰', title: pl(t.overdue, 'überfällige Ausleihe', 'überfällige Ausleihen'), hint: 'Liste ansehen', href: '#/ausleihen?state=overdue' } : null,
      t.reservations > 0 ? { kind: 'info', icon: '🔖', title: pl(t.reservations, 'offene Vormerkung', 'offene Vormerkungen'), hint: 'Medien bereitlegen', href: '#/vormerkungen' } : null,
      t.defect > 0 ? { kind: 'warn', icon: '🛠️', title: pl(t.defect, 'defektes Medium', 'defekte Medien'), hint: 'Im Bestand ansehen', href: '#/bestand?status=defect' } : null,
      t.orphanedAccounts > 0 ? { kind: 'warn', icon: '👤', title: pl(t.orphanedAccounts, 'Konto nicht mehr im AD', 'Konten nicht mehr im AD'), hint: 'Haben noch Medien ausgeliehen', href: d.canReports ? '#/statistik' : '#/ausleihen' } : null,
      t.failedMails > 0 ? { kind: 'bad', icon: '✉️', title: pl(t.failedMails, 'Mail nicht zustellbar', 'Mails nicht zustellbar'), hint: 'Warteschlange prüfen', href: '#/benachrichtigungen' } : null,
      t.metaReview > 0 ? { kind: 'info', icon: '📝', title: pl(t.metaReview, 'Änderung wartet auf Bestätigung', 'Änderungen warten auf Bestätigung'), hint: 'Katalogdaten anderer Schulen prüfen', href: '#/aenderungen' } : null,
      d.adHealth && (d.adHealth.state === 'down' || d.adHealth.state === 'config') ? { kind: 'bad', icon: '🔌', title: d.adHealth.state === 'down' ? 'Active Directory nicht erreichbar' : 'Anmeldung über das AD gestört', hint: d.adHealth.audience === 'owner' ? 'Einstellungen → Active Directory prüfen' : 'Anmeldung mit Schulkonto schlägt fehl – Schulträger informieren', href: d.adHealth.audience === 'owner' ? AD_SETTINGS_HREF : '#/' } : null,
      d.adHealth && d.adHealth.state === 'degraded' ? { kind: 'warn', icon: '🔌', title: pl(d.adHealth.down, 'Domänencontroller nicht erreichbar', 'Domänencontroller nicht erreichbar'), hint: 'Fail-Over aktiv – Einstellungen → Active Directory', href: AD_SETTINGS_HREF } : null,
      d.metaChanges && d.metaChanges.mine > 0 ? { kind: 'info', icon: '⏳', title: pl(d.metaChanges.mine, 'eigene Änderung offen', 'eigene Änderungen offen'), hint: 'Wartet auf Bestätigung durch eine andere Schule', href: '#/aenderungen?tab=mine' } : null,
    ].filter(Boolean);
    box.append(h('h2', null, 'Das braucht Aufmerksamkeit'));
    if (todo.length) {
      box.append(h('div', { class: 'todo' }, todo.map((c) => h('a', { class: 'todo-card ' + c.kind, href: c.href },
        h('span', { class: 'ti', 'aria-hidden': 'true' }, c.icon), h('span', { class: 'tt' }, h('strong', null, c.title), h('small', null, c.hint)), h('span', { class: 'go', 'aria-hidden': 'true' }, '›')))));
    } else {
      box.append(h('div', { class: 'allclear' }, h('span', { class: 'ic', 'aria-hidden': 'true' }, '✓'),
        h('div', null, h('strong', null, 'Alles in Ordnung'), h('small', null, 'Im Moment gibt es nichts, worum Sie sich kümmern müssten.'))));
    }

    // 3) Schulträger (alle Schulen): Überblick je Schule mit Wechsel in die Schule
    if (Array.isArray(d.schools) && d.schools.length) {
      const openSchool = async (id) => {
        await setActingTenant(id);
      };
      box.append(h('h2', null, 'Schulen im Überblick'),
        h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Schule'), h('th', null, 'Medien'), h('th', null, 'Ausgeliehen'), h('th', null, 'Überfällig'), h('th', null, 'Defekt'), h('th', null, ''))),
          h('tbody', null, d.schools.map((s) => h('tr', null,
            h('td', null, h('strong', null, s.shortName)), h('td', null, nf(s.items)), h('td', null, nf(s.loaned)),
            h('td', null, s.overdue ? badge(String(s.overdue), 'bad') : badge('0')), h('td', null, s.defect ? badge(String(s.defect), 'warn') : badge('0')),
            h('td', { class: 'actions' }, h('button', { class: 'btn small', type: 'button', onclick: () => openSchool(s.id) }, 'Öffnen ›'))))))));
    }

    // 4) Heute + Bestand nebeneinander
    const grid = h('div', { class: 'dashgrid' });
    const stat = (n, label, href) => h('a', { class: 'stat', href }, h('span', { class: 'num' }, nf(n)), h('span', { class: 'lbl' }, label));
    const stats = [];
    if (d.canLoans) stats.push(stat(tl.loans, 'Ausleihen heute', '#/ausleihen'), stat(tl.returns, 'Rückgaben heute', '#/ausleihen?state=returned'));
    if (can('bookings.create')) stats.push(stat(tl.bookings, tl.bookings === 1 ? 'Reservierung heute' : 'Reservierungen heute', '#/kalender'));
    if (stats.length) {
      const card = h('section', { class: 'card dashcard' }, h('h2', null, 'Heute'), h('div', { class: 'stats' }, stats));
      if (can('bookings.create')) {
        const nb = tl.nextBookings || [];
        const hm = (s) => new Date(s).toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' });
        card.append(h('h3', null, 'Nächste Reservierungen heute'));
        if (!nb.length) card.append(h('p', { class: 'muted' }, 'Für den Rest des Tages ist nichts reserviert.'));
        else card.append(h('ul', { class: 'agenda' }, nb.map((b) => h('li', null,
          h('span', { class: 'when' }, `${hm(b.startsAt)}–${hm(b.endsAt)}`),
          h('span', { class: 'what' }, h('strong', null, b.title + (Number(b.itemCount) > 1 ? ` und ${Number(b.itemCount) - 1} weitere` : '')),
            h('small', null, joinNice([b.userLabel, b.purpose, d.scopeAll ? b.tenantName : '']))))),
        ), h('p', null, h('a', { href: '#/kalender' }, 'Zum Kalender ›')));
      }
      grid.append(card);
    }
    if (inv.total > 0 || (d.byType && d.byType.length)) {
      const total = Number(inv.total);
      const onTime = Math.max(0, Number(inv.loaned) - Number(inv.overdue));
      const segs = [
        ['ok', 'verfügbar', Number(inv.available), '#/bestand?availability=available'],
        ['loan', 'ausgeliehen', Number(inv.loaned), '#/bestand?availability=loaned', onTime],
        ['bad', 'davon überfällig', Number(inv.overdue), '#/bestand?availability=overdue'],
        ['warn', 'defekt', Number(inv.defect), '#/bestand?status=defect'],
      ];
      const parts = [['ok', Number(inv.available)], ['loan', onTime], ['bad', Number(inv.overdue)], ['warn', Number(inv.defect)]];
      const denom = Math.max(total, parts.reduce((a, [, n]) => a + n, 0), 1);
      const stack = h('div', { class: 'stack', role: 'img', 'aria-label': `${nf(total)} Medien: ${segs.map((s) => `${nf(s[2])} ${s[1]}`).join(', ')}` });
      parts.filter(([, n]) => n > 0).forEach(([k, n]) => { const seg = h('span', { class: 'seg ' + k }); seg.style.width = (n / denom * 100) + '%'; stack.append(seg); });
      const card = h('section', { class: 'card dashcard' },
        h('h2', null, 'Bestand'),
        h('div', { class: 'invhead' }, h('span', { class: 'num' }, nf(total)), h('span', { class: 'lbl' }, total === 1 ? 'Medium' : 'Medien')),
        stack,
        h('ul', { class: 'legend' }, segs.map(([k, label, n, href]) => h('li', null, h('a', { href }, h('span', { class: 'sw ' + k, 'aria-hidden': 'true' }), h('span', { class: 'lt' }, label), h('strong', null, nf(n)))))));
      if (d.byType && d.byType.length) {
        card.append(h('div', { class: 'table-wrap flat' }, h('table', { class: 'data compact' },
          h('thead', null, h('tr', null, h('th', null, 'Art'), h('th', null, 'Gesamt'), h('th', null, 'Frei'), h('th', null, 'Aus'), h('th', null, 'Überf.'), h('th', null, 'Defekt'))),
          h('tbody', null, d.byType.map((r) => h('tr', { class: 'clickable', onclick: () => { location.hash = '#/bestand?' + qs({ type: r.itemType }); } },
            h('td', null, h('a', { href: '#/bestand?' + qs({ type: r.itemType }), onclick: (e) => e.stopPropagation() }, `${TYPE_ICON[r.itemType] || ''} ${TYPES_PL[r.itemType] || r.itemType}`)),
            h('td', null, nf(r.total)), h('td', null, nf(r.available)), h('td', null, nf(r.loaned)),
            h('td', null, r.overdue ? badge(String(r.overdue), 'bad') : '0'), h('td', null, r.defect ? badge(String(r.defect), 'warn') : '0')))))));
      }
      grid.append(card);
    }
    if (grid.children.length) box.append(grid);

    // 5) Überfällige Ausleihen (nur mit dem Recht "Ausleihe und Rückgabe")
    if (d.canLoans && t.overdue > 0) {
      box.append(h('h2', null, 'Überfällige Ausleihen ', badge(String(t.overdue), 'bad')),
        h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Medium'), h('th', null, 'Entleiher'), h('th', null, 'Fällig seit'), h('th', null, 'Tage'))),
          h('tbody', null, d.overdue.map((l) => h('tr', null, h('td', null, h('strong', null, l.title), h('span', { class: 'sub mono' }, l.invNo)), h('td', null, l.borrower, isAdmin() ? h('span', { class: 'sub' }, l.tenantName) : null), h('td', null, fmtDate(l.dueDate)), h('td', null, badge(String(l.daysOverdue), 'bad'))))))),
        h('p', null, h('a', { href: '#/ausleihen?state=overdue' }, t.overdue > d.overdue.length ? `Alle ${nf(t.overdue)} überfälligen Ausleihen anzeigen ›` : 'Alle Ausleihen anzeigen ›')));
    }
  }

  // ------------------------------------------------------------------ Ausleihe & Rückgabe
  function borrowerPicker(tenantId, pre) {
    let chosen = pre || null;
    let free = false;
    const chipBox = h('div');
    const search = h('input', { type: 'search', placeholder: 'Name oder Konto suchen (mind. 2 Zeichen) …', autocomplete: 'off', 'aria-label': 'Person suchen' });
    const list = h('div', { class: 'results', hidden: true });
    const freeIn = h('input', { type: 'text', maxlength: '80', placeholder: 'z. B. Klasse 7a oder Raum 12', hidden: true, 'aria-label': 'Bezeichnung' });
    const cb = h('input', { type: 'checkbox', onchange: (e) => { free = e.target.checked; sync(); } });
    function sync() {
      search.hidden = free || !!chosen; freeIn.hidden = !free; list.hidden = true;
      clear(chipBox);
      if (!free && chosen) chipBox.append(h('span', { class: 'chip' }, chosen.displayName || chosen.name, h('button', { class: 'btn ghost small', type: 'button', 'aria-label': 'Auswahl entfernen', onclick: () => { chosen = null; sync(); search.focus(); } }, '×')));
    }
    search.addEventListener('input', debounce(async () => {
      if (search.value.trim().length < 2) { list.hidden = true; return; }
      try {
        const d = await api('GET', '/api/users/search?' + qs({ q: search.value.trim(), tenant: tenantId }));
        clear(list);
        if (!d.users.length) list.append(h('div', { class: 'empty' }, 'Keine Person gefunden.'));
        d.users.forEach((u) => list.append(h('button', { type: 'button', onclick: () => { chosen = u; search.value = ''; sync(); } },
          h('strong', null, u.displayName), ' ', h('small', null, u.sam + (u.isTeacher ? ' · Lehrkraft' : '') + (u.openLoans ? ` · ${u.openLoans} ausgeliehen` : '')))));
        list.hidden = false;
      } catch (e) { toast(e.message, true); }
    }, 250));
    sync();
    return {
      node: h('div', null, chipBox, search, list, freeIn, h('div', null, h('label', { class: 'check' }, cb, 'Gruppe / Freitext statt Person (z. B. Klasse)'))),
      get() {
        if (free) { const v = freeIn.value.trim(); if (!v) throw new Error('Bitte eine Bezeichnung eingeben.'); return { borrowerLabel: v }; }
        if (!chosen) throw new Error('Bitte eine Person auswählen.');
        return { borrowerSam: chosen.sam };
      },
    };
  }

  async function viewDesk(box, params) {
    let mode = 'lend';
    const log = h('ul', { class: 'log', 'aria-live': 'polite' });
    const panel = h('div');
    const scan = h('input', { type: 'text', class: 'scan', placeholder: 'Inventarnummer oder Gruppen-Etikett (GR-…) scannen und Enter drücken …', autocomplete: 'off', autocapitalize: 'characters', spellcheck: 'false', 'aria-label': 'Inventarnummer' });
    const defect = h('input', { type: 'checkbox' });
    const defectRow = h('div', { class: 'desk-defect', hidden: true }, h('label', { class: 'check' }, defect, 'Zurückgegebenes Medium als defekt markieren'));
    const tabBtn = (id, label) => h('button', { type: 'button', role: 'tab', 'aria-selected': id === mode ? 'true' : 'false', onclick: () => setMode(id) }, label);
    const tabs = h('div', { class: 'tabs', role: 'tablist' });
    const groupSel = select([['', 'Gruppe wählen …']], '', (v) => { if (v) { showGroup(v); groupSel.value = ''; } }, { 'aria-label': 'Gruppe wählen' });
    const groupRow = h('div', { class: 'toolbar desk-group', hidden: true }, h('span', { class: 'muted' }, 'Ganze Gruppe (z. B. Tablet-Koffer) auf einmal:'), groupSel);
    api('GET', '/api/groups').then((d) => {
      const gs = d.groups.filter((g) => g.memberCount > 0);
      gs.forEach((g) => groupSel.append(h('option', { value: g.code }, `${g.name} (${g.code}) – ${g.availableCount} von ${g.memberCount} verfügbar`)));
      groupRow.hidden = !gs.length;
    }).catch(() => { /* Gruppen sind optional */ });
    function setMode(m) {
      mode = m; clear(panel); clear(tabs);
      tabs.append(tabBtn('lend', 'Ausleihe'), tabBtn('return', 'Rückgabe'));
      defectRow.hidden = m !== 'return';
      scan.placeholder = m === 'lend' ? 'Inventarnummer oder Gruppen-Etikett (GR-…) scannen und Enter drücken …' : 'Zurückgegebenes Medium scannen – wird sofort verbucht (Gruppen-Etikett: ganze Gruppe)';
      scan.focus();
    }
    const addLog = (text, kind, extra) => { log.prepend(h('li', { class: kind || '' }, text, extra ? [' ', extra] : null)); while (log.children.length > 25) log.lastChild.remove(); };

    scan.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      e.preventDefault();
      const v = scan.value.trim().toUpperCase();
      scan.value = '';
      if (!v) return;
      if (/^GR-\d{4,12}$/.test(v)) showGroup(v);
      else if (mode === 'lend') showLend(v);
      else doReturn(v);
    });

    async function doReturn(inv, silentFocus) {
      try {
        const r = await api('POST', '/api/loans/return', { invNo: inv, markDefect: defect.checked });
        addLog(`Zurückgenommen: ${r.title} (${r.invNo}) von ${r.borrower}` + (r.overdue ? ' – war überfällig' : ''), '',
          can('items.edit') ? h('button', { class: 'btn small', type: 'button', onclick: () => damageDialog(r.invNo, r.title) }, 'Schaden melden …') : null);
        if (r.markedDefect) addLog('Das Medium wurde als defekt markiert.', 'note');
        if (r.nextReservation) addLog(`Bitte bereitlegen: vorgemerkt für ${r.nextReservation}.`, 'note');
        defect.checked = false;
        return true;
      } catch (e) { addLog(`${inv}: ${e.message}`, 'err'); return false; } finally { if (!silentFocus) scan.focus(); }
    }

    // Eine Zeile der Medienliste einer Gruppe (mit oder ohne Auswahlfeld)
    function memberRow(m, checkbox, extra) {
      const id = checkbox ? 'm' + (++state.seq) : null;
      if (checkbox) checkbox.id = id;
      const main = h(checkbox ? 'label' : 'span', { class: 'pick-main', for: id }, h('strong', null, m.title), h('small', { class: 'sub' }, joinNice([m.invNo, m.serialNo, m.category])));
      return h('div', { class: 'pick' + (checkbox ? '' : ' off') }, checkbox, main, extra);
    }

    // Gruppe (Set) an der Theke: alle verfügbaren Medien in einem Zug ausleihen, alle ausgeliehenen in einem Zug zurücknehmen
    async function showGroup(key) {
      clear(panel);
      let g;
      try { g = await api('GET', '/api/groups/' + encodeURIComponent(key)); } catch (e) { addLog(`${key}: ${e.message}`, 'err'); scan.focus(); return; }
      const lendable = g.members.filter((m) => !m.loaned && m.status === 'active' && m.loanable !== false);
      const loanedM = g.members.filter((m) => m.loaned);
      const blocked = g.members.filter((m) => !m.loaned && (m.status !== 'active' || m.loanable === false));
      const card = h('div', { class: 'card itemcard groupcard' },
        h('div', { class: 'head' },
          h('div', null, h('h2', null, g.name), h('span', { class: 'muted' }, joinNice(['Gruppe ' + g.code, g.description]))),
          h('div', { class: 'badges' }, badge(`${lendable.length} verfügbar`, lendable.length ? 'ok' : ''), loanedM.length ? badge(`${loanedM.length} ausgeliehen`, 'warn') : null, blocked.length ? badge(`${blocked.length} nicht ausleihbar`, 'bad') : null)));
      if (!g.members.length) {
        card.append(h('p', null, 'Diese Gruppe enthält noch keine Medien. Fügen Sie unter „Gruppen & Sets“ oder im Bestand Medien hinzu.'));
        panel.append(card); return;
      }

      // ---- Ausleihe
      let lendPart = null;
      if (lendable.length) {
        const sel = new Set(lendable.map((m) => m.invNo));
        const picker = borrowerPicker(g.tenantId);
        const due = h('input', { type: 'date', value: g.defaultDueDate, min: todayIso() });
        const notes = h('input', { type: 'text', maxlength: '300' });
        const lendBtn = h('button', { class: 'btn primary', type: 'button' }, 'Ausleihen');
        const countLbl = h('span', { class: 'muted' });
        const upd = () => {
          countLbl.textContent = `${sel.size} von ${lendable.length} ausgewählt`;
          lendBtn.disabled = !sel.size;
          lendBtn.textContent = sel.size === lendable.length ? `Alle ${sel.size} Medien ausleihen` : `${sel.size} Medien ausleihen`;
        };
        const rows = h('div', { class: 'picklist', role: 'group', 'aria-label': 'Verfügbare Medien der Gruppe' }, lendable.map((m) => memberRow(m, h('input', { type: 'checkbox', checked: true, 'aria-label': m.title, onchange: (e) => { if (e.target.checked) sel.add(m.invNo); else sel.delete(m.invNo); upd(); } }))));
        const setAll = (on) => { rows.querySelectorAll('input[type=checkbox]').forEach((c) => (c.checked = on)); sel.clear(); if (on) lendable.forEach((m) => sel.add(m.invNo)); upd(); };
        const submit = async (flags) => {
          const who = picker.get();
          try {
            return await api('POST', `/api/groups/${g.id}/lend`, Object.assign({ invNos: [...sel], dueDate: due.value, notes: notes.value }, flags, who));
          } catch (e) {
            if (e.code === 'reserved' && await confirmBox('Medium ist vorgemerkt', e.message + ' Trotzdem ausleihen?', 'Trotzdem ausleihen')) return submit(Object.assign({}, flags, { ignoreReservation: true }));
            if (e.code === 'booked' && await confirmBox('Im Kalender reserviert', e.message + ' Trotzdem ausleihen?', 'Trotzdem ausleihen')) return submit(Object.assign({}, flags, { ignoreBooking: true }));
            throw e;
          }
        };
        lendBtn.addEventListener('click', async () => {
          lendBtn.disabled = true;
          try {
            const r = await submit({});
            if (r) { addLog(`Gruppe „${r.group}“ ausgeliehen: ${r.count} Medien an ${r.borrower} bis ${fmtDate(r.dueDate)}`); toast(`${r.count} Medien ausgeliehen.`); clear(panel); scan.focus(); }
          } catch (e) { toast(e.message, true); } finally { upd(); }
        });
        upd();
        lendPart = h('section', { class: 'groupsec' },
          h('h3', null, 'Ausleihen'),
          h('div', { class: 'toolbar' }, countLbl, h('button', { class: 'btn small', type: 'button', onclick: () => setAll(true) }, 'Alle'), h('button', { class: 'btn small', type: 'button', onclick: () => setAll(false) }, 'Keine')),
          rows,
          h('div', { class: 'form-grid' },
            h('div', { class: 'field full' }, h('label', null, 'Entleiher'), picker.node),
            field('Fällig am', due, `Standard-Leihfrist: ${g.defaultDays} Tage (bei unterschiedlichen Fristen gilt die kürzeste)`), field('Bemerkung (optional)', notes)),
          h('div', { class: 'toolbar' }, lendBtn, h('button', { class: 'btn', type: 'button', onclick: () => { clear(panel); scan.focus(); } }, 'Abbrechen')));
      }

      // ---- Rückgabe / Verlängerung
      let returnPart = null;
      if (loanedM.length) {
        const selR = new Set(loanedM.map((m) => m.invNo));
        const defects = new Set();
        const countR = h('span', { class: 'muted' });
        const retBtn = h('button', { class: 'btn primary', type: 'button' }, 'Zurücknehmen');
        const renBtn = h('button', { class: 'btn', type: 'button' }, 'Verlängern');
        const updR = () => { countR.textContent = `${selR.size} von ${loanedM.length} ausgewählt`; retBtn.disabled = renBtn.disabled = !selR.size; retBtn.textContent = selR.size === loanedM.length ? `Alle ${selR.size} zurücknehmen` : `${selR.size} zurücknehmen`; };
        const rowsR = h('div', { class: 'picklist', role: 'group', 'aria-label': 'Ausgeliehene Medien der Gruppe' }, loanedM.map((m) => memberRow(m,
          h('input', { type: 'checkbox', checked: true, 'aria-label': m.title, onchange: (e) => { if (e.target.checked) selR.add(m.invNo); else selR.delete(m.invNo); updR(); } }),
          [h('small', { class: 'sub' }, m.borrower), m.overdue ? badge('überfällig seit ' + fmtDate(m.dueDate), 'bad') : badge('bis ' + fmtDate(m.dueDate), 'warn'),
            h('label', { class: 'check small', title: 'Beim Zurücknehmen als defekt markieren' }, h('input', { type: 'checkbox', 'aria-label': 'defekt: ' + m.title, onchange: (e) => { if (e.target.checked) defects.add(m.invNo); else defects.delete(m.invNo); } }), 'defekt')])));
        const setAllR = (on) => { rowsR.querySelectorAll('.pick > input[type=checkbox]').forEach((c) => (c.checked = on)); selR.clear(); if (on) loanedM.forEach((m) => selR.add(m.invNo)); updR(); };
        retBtn.addEventListener('click', async () => {
          retBtn.disabled = true;
          try {
            const invs = [...selR];
            const r = await api('POST', '/api/loans/return-many', { invNos: invs, defects: invs.filter((i) => defects.has(i)) });
            addLog(`Gruppe „${g.name}“: ${r.returned} Medien zurückgenommen` + (r.defect ? `, ${r.defect} als defekt markiert` : ''));
            (r.reservations || []).forEach((n) => addLog(`Bitte bereitlegen: ${n.title} (${n.invNo}) ist für ${n.name} vorgemerkt.`, 'note'));
            if (r.skipped && r.skipped.length) addLog(`${r.skipped.length} Medien waren nicht (mehr) ausgeliehen.`, 'note');
            toast(`${r.returned} Medien zurückgenommen.`);
            await showGroup(g.code);
          } catch (e) { toast(e.message, true); updR(); }
        });
        renBtn.addEventListener('click', async () => {
          renBtn.disabled = true;
          try {
            const ids = loanedM.filter((m) => selR.has(m.invNo)).map((m) => m.loanId);
            const r = await api('POST', '/api/loans/renew-many', { loanIds: ids });
            addLog(`Gruppe „${g.name}“: ${r.renewed} Medien verlängert bis ${fmtDate(r.dueDate)}`);
            toast(`${r.renewed} Medien verlängert.`);
            await showGroup(g.code);
          } catch (e) { toast(e.message, true); updR(); }
        });
        updR();
        returnPart = h('section', { class: 'groupsec' },
          h('h3', null, 'Zurücknehmen / verlängern'),
          h('div', { class: 'toolbar' }, countR, h('button', { class: 'btn small', type: 'button', onclick: () => setAllR(true) }, 'Alle'), h('button', { class: 'btn small', type: 'button', onclick: () => setAllR(false) }, 'Keine')),
          rowsR, h('div', { class: 'toolbar' }, retBtn, renBtn));
      }
      if (mode === 'return') card.append(returnPart, lendPart); else card.append(lendPart, returnPart);
      if (blocked.length) card.append(h('section', { class: 'groupsec' }, h('h3', null, 'Nicht ausleihbar'), h('div', { class: 'picklist' }, blocked.map((m) => memberRow(m, null, badge(STATUS[m.status] || m.status, 'bad'))))));
      panel.append(card);
    }

    async function showLend(inv, pre) {
      clear(panel);
      let it;
      try { it = await api('GET', '/api/lookup/' + encodeURIComponent(inv)); } catch (e) { addLog(`${inv}: ${e.message}`, 'err'); scan.focus(); return; }
      const head = h('div', { class: 'head' }, h('div', { class: 'media' }, coverImg(it.coverId, it.itemType, 'thumb'), h('div', null, h('h2', null, it.title), h('span', { class: 'muted' }, [TYPES[it.itemType], it.creator].filter(Boolean).join(' · ') + ' · '), h('span', { class: 'mono' }, it.invNo))), statusBadge(Object.assign({}, it, { status: it.status })));
      const card = h('div', { class: 'card itemcard' }, head);
      if (it.own && it.groupId) {
        card.append(h('p', { class: 'groupnote' }, groupBadge(it.groupName), ' ', h('button', { class: 'btn small', type: 'button', onclick: () => showGroup(it.groupCode) }, 'Ganze Gruppe ' + (mode === 'return' ? 'zurücknehmen' : 'ausleihen') + ' …')));
      }
      if (!it.own) {
        card.append(h('p', null, `Dieses Medium gehört zu „${it.tenantName}“ und kann hier nicht ausgeliehen oder zurückgenommen werden.`));
      } else if (it.status !== 'active') {
        card.append(h('p', null, `Status: ${STATUS[it.status]}. Das Medium kann nicht ausgeliehen werden.`));
      } else if (it.loaned) {
        card.append(h('dl', { class: 'kv' }, h('dt', null, 'Ausgeliehen an'), h('dd', null, it.borrower), h('dt', null, 'Seit'), h('dd', null, fmtDateTime(it.loanDate)), h('dt', null, 'Fällig am'), h('dd', null, fmtDate(it.dueDate))),
          h('div', { class: 'toolbar' },
            h('button', { class: 'btn primary', type: 'button', onclick: async () => { if (await doReturn(it.invNo, true)) clear(panel); scan.focus(); } }, 'Zurücknehmen'),
            h('button', { class: 'btn', type: 'button', onclick: async () => { try { const r = await api('POST', `/api/loans/${it.loanId}/renew`, {}); toast('Verlängert bis ' + fmtDate(r.dueDate)); addLog(`Verlängert: ${it.title} bis ${fmtDate(r.dueDate)}`); clear(panel); scan.focus(); } catch (e) { toast(e.message, true); } } }, `Verlängern (+${it.defaultDays} Tage)`)));
      } else if (it.loanable === false) {
        card.append(h('p', null, badge('nicht ausleihbar'), ' Dieses Medium ist nicht zur Ausleihe freigegeben. Die Freigabe „ausleihbar“ wird im Bestand gesetzt (Bearbeiten).'));
      } else {
        const picker = borrowerPicker(it.tenantId, pre);
        const due = h('input', { type: 'date', value: it.defaultDueDate, min: todayIso() });
        const notes = h('input', { type: 'text', maxlength: '300' });
        if (it.reservations.length) card.append(h('p', null, badge('Vorgemerkt', 'warn'), ' für: ' + it.reservations.map((r) => r.name).join(', ')));
        const submit = async (flags) => {
          const who = picker.get();
          try {
            return await api('POST', '/api/loans', Object.assign({ invNo: it.invNo, dueDate: due.value, notes: notes.value }, flags, who));
          } catch (e) {
            if (e.code === 'reserved' && await confirmBox('Medium ist vorgemerkt', e.message + ' Trotzdem ausleihen?', 'Trotzdem ausleihen')) return submit(Object.assign({}, flags, { ignoreReservation: true }));
            if (e.code === 'booked' && await confirmBox('Im Kalender reserviert', e.message + ' Trotzdem ausleihen?', 'Trotzdem ausleihen')) return submit(Object.assign({}, flags, { ignoreBooking: true }));
            throw e;
          }
        };
        card.append(
          h('div', { class: 'form-grid' },
            h('div', { class: 'field full' }, h('label', null, 'Entleiher'), picker.node),
            field('Fällig am', due, `Standard-Leihfrist: ${it.defaultDays} Tage`), field('Bemerkung (optional)', notes)),
          h('div', { class: 'toolbar' }, h('button', {
            class: 'btn primary', type: 'button',
            onclick: async (ev) => {
              const b = ev.currentTarget; b.disabled = true;
              try {
                const r = await submit({});
                if (r) { addLog(`Ausgeliehen: ${r.title} (${r.invNo}) an ${r.borrower} bis ${fmtDate(r.dueDate)}`); toast('Ausleihe gespeichert.'); clear(panel); scan.focus(); }
              } catch (e) { toast(e.message, true); } finally { b.disabled = false; }
            },
          }, 'Ausleihen'), h('button', { class: 'btn', type: 'button', onclick: () => { clear(panel); scan.focus(); } }, 'Abbrechen')));
      }
      panel.append(card);
    }

    box.append(h('h1', null, 'Ausleihe & Rückgabe'), tabs, scan, groupRow, defectRow, panel, log);
    setMode('lend');
    if (params.get('group')) showGroup(params.get('group').toUpperCase());
    else if (params.get('inv')) showLend(params.get('inv').toUpperCase(), params.get('sam') ? { sam: params.get('sam'), displayName: params.get('name') || params.get('sam') } : null);
  }

  // ------------------------------------------------------------------ Bestand
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

  // ---- Standard-Bildgröße (Version 9): alle Titelbilder sind gleich groß (Vorgabe vom Server, normal 400 × 600 Pixel, JPEG).
  // Die Umrechnung geschieht im Browser; der Server lehnt Bilder in anderer Größe ab und entfernt so auch fremde Metadaten (EXIF).
  function imageSpec() {
    const s = (state.me && state.me.settings && state.me.settings.image) || {};
    return { width: Math.max(1, Number(s.width) || 400), height: Math.max(1, Number(s.height) || 600), quality: Math.min(1, Math.max(0.3, Number(s.quality) || 0.85)) };
  }
  const loadImageEl = (src) => new Promise((res, rej) => { const i = new Image(); i.onload = () => res(i); i.onerror = () => rej(new Error('Das Bild konnte nicht gelesen werden.')); i.src = src; });
  // Mittlere Farbe des äußersten Bildrandes (2 Pixel): Hintergrund, wenn das Bild nicht formatfüllend passt (z. B. quadratisches CD-Cover).
  function edgeColor(img) {
    try {
      const sc = Math.min(1, 400 / Math.max(img.naturalWidth, img.naturalHeight));
      const w = Math.max(2, Math.round(img.naturalWidth * sc)), hh = Math.max(2, Math.round(img.naturalHeight * sc));
      const c = document.createElement('canvas');
      c.width = w; c.height = hh;
      const x = c.getContext('2d', { willReadFrequently: true });
      x.fillStyle = '#fff'; x.fillRect(0, 0, w, hh); x.drawImage(img, 0, 0, w, hh);
      const t = Math.max(1, Math.min(2, Math.floor(Math.min(w, hh) / 2)));
      let r = 0, g = 0, b = 0, k = 0;
      const add = (sx, sy, sw, sh) => {
        if (sw < 1 || sh < 1) return;
        const d = x.getImageData(sx, sy, sw, sh).data;
        for (let i = 0; i < d.length; i += 4) { r += d[i]; g += d[i + 1]; b += d[i + 2]; k++; }
      };
      add(0, 0, w, t); add(0, hh - t, w, t); add(0, t, t, hh - 2 * t); add(w - t, t, t, hh - 2 * t);
      return k ? `rgb(${Math.round(r / k)},${Math.round(g / k)},${Math.round(b / k)})` : '#fff';
    } catch { return '#fff'; }
  }
  // Bild auf Standardgröße bringen. Liegt das Seitenverhältnis nahe an 2:3, wird der Rand abgeschnitten (füllt das Format);
  // sonst bleibt das ganze Bild sichtbar und der Rest wird mit der Randfarbe aufgefüllt.
  async function standardImage(src) {
    const spec = imageSpec();
    const img = await loadImageEl(src);
    const iw = img.naturalWidth, ih = img.naturalHeight;
    if (!iw || !ih) throw new Error('Das Bild konnte nicht gelesen werden.');
    const canvas = document.createElement('canvas');
    canvas.width = spec.width; canvas.height = spec.height;
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingQuality = 'high';
    const rel = (iw / ih) / (spec.width / spec.height);
    ctx.fillStyle = (rel >= 0.85 && rel <= 1.18) ? '#fff' : edgeColor(img);
    ctx.fillRect(0, 0, spec.width, spec.height);
    const fillsFrame = rel >= 0.85 && rel <= 1.18;
    const scale = fillsFrame ? Math.max(spec.width / iw, spec.height / ih) : Math.min(spec.width / iw, spec.height / ih);
    const dw = iw * scale, dh = ih * scale;
    ctx.drawImage(img, (spec.width - dw) / 2, (spec.height - dh) / 2, dw, dh);
    return canvas.toDataURL('image/jpeg', spec.quality);
  }
  // Datei aus dem Auswahldialog -> Standardbild (data-URL)
  async function prepareImage(file) {
    if (!file || !/^image\/(jpeg|png|webp|gif)$/.test(file.type)) throw new Error('Bitte ein Bild im Format JPEG, PNG, WebP oder GIF wählen.');
    if (file.size > 12 * 1024 * 1024) throw new Error('Die Bilddatei ist zu groß (höchstens 12 MB).');
    const dataUrl = await new Promise((res, rej) => { const r = new FileReader(); r.onload = () => res(r.result); r.onerror = () => rej(new Error('Die Datei konnte nicht gelesen werden.')); r.readAsDataURL(file); });
    return standardImage(dataUrl);
  }
  // Bild vom Server (Cover-Suche/Bildauswahl liefern {data, type, source}) umrechnen und als Standardbild speichern.
  async function storeRemoteImage(r) {
    const dataUrl = await standardImage(`data:${/^image\/[a-z0-9.+-]+$/.test(r.type || '') ? r.type : 'image/jpeg'};base64,${r.data}`);
    return api('POST', '/api/images', { data: dataUrl, source: r.source || 'search' });
  }

  // ================================================================== Version 8: Schäden, Zwischenspeicher, Bildauswahl
  // Schäden: Die Bibliotheksadmins einer Schule legen Schadenarten je Grundart an (Schadenmatrix, Seite „Schadenarten“).
  // Am Exemplar werden die zutreffenden Schäden per Häkchen gewählt; abgewählte gelten als behoben.
  const countOf = (x) => (Array.isArray(x) ? x.length : (x ? 1 : 0));
  function damageChecklist(options, checked, onChange) {
    const wrap = h('div', { class: 'dmg-list', role: 'group', 'aria-label': 'Schäden' });
    options.forEach((o) => {
      const cb = h('input', { type: 'checkbox', checked: checked.has(o.id), onchange: () => { if (cb.checked) checked.add(o.id); else checked.delete(o.id); if (onChange) onChange(); } });
      wrap.append(h('label', { class: 'check dmg' }, cb, h('span', null, o.label),
        o.blocksUse ? badge('macht unbrauchbar', 'bad') : null, o.active === false ? badge('nicht mehr auswählbar') : null));
    });
    return wrap;
  }
  const BLOCKING_HINT = 'Ein angekreuzter Schaden macht das Medium unbrauchbar: Es wird auf „defekt“ gesetzt (sobald es nicht ausgeliehen ist) und Vormerkungen werden aufgehoben.';
  const NO_DAMAGE_TYPES = 'Für diese Grundart sind noch keine Schadenarten angelegt. Bibliotheksadmins legen sie unter „Schadenarten“ an.';

  // Schäden eines vorhandenen Exemplars erfassen oder beheben (z. B. nach der Rückgabe oder aus der Bestandsliste)
  async function damageDialog(inv, title, onSaved) {
    let d;
    try { d = await api('GET', `/api/items/${encodeURIComponent(inv)}/damages`); } catch (e) { toast(e.message, true); return; }
    const checked = new Set(d.open.filter((x) => x.damageTypeId).map((x) => x.damageTypeId));
    const hint = h('p', { class: 'muted', 'aria-live': 'polite' });
    const upd = () => {
      const blocking = d.options.some((o) => checked.has(o.id) && o.blocksUse);
      hint.textContent = blocking ? BLOCKING_HINT : (d.status === 'defect' ? 'Das Medium ist als „defekt“ markiert. Nach der Reparatur stellen Sie den Status im Medien-Dialog wieder auf „aktiv“.' : '');
    };
    upd();
    const list = damageChecklist(d.options, checked, upd);
    const hist = d.history.length ? h('details', { class: 'members' }, h('summary', null, `Behobene Schäden (${d.history.length})`),
      h('ul', null, d.history.map((x) => h('li', null, `${x.label} – gemeldet ${fmtDate(x.reportedAt)}, behoben ${fmtDate(x.resolvedAt)}`)))) : null;
    const actions = [{ label: d.options.length ? 'Abbrechen' : 'Schließen', onClick: (x) => x.close() }];
    if (d.options.length) {
      actions.push({
        label: 'Speichern', kind: 'primary',
        onClick: async (x) => {
          const r = await api('PUT', `/api/items/${encodeURIComponent(inv)}/damages`, { damageIds: [...checked] });
          const a = countOf(r.added); const b = countOf(r.resolved);
          toast(a || b ? `Gespeichert: ${a} Schaden erfasst, ${b} behoben.` + (r.statusChanged ? ' Das Medium wurde als defekt markiert.' : '') + (r.cancelledBookings ? ` ${r.cancelledBookings} Kalender-Reservierung(en) wurden storniert.` : '') : 'Keine Änderung.');
          x.close(); if (onSaved) onSaved();
        },
      });
    }
    modal({
      title: 'Schäden erfassen',
      body: h('div', null,
        h('p', null, h('strong', null, title || inv), ' ', h('span', { class: 'mono' }, inv)),
        d.options.length ? [h('p', { class: 'muted' }, 'Zutreffende Schäden ankreuzen. Entfernte Häkchen gelten als behoben.'), list] : h('p', { class: 'muted' }, NO_DAMAGE_TYPES),
        hint, hist),
      actions,
    });
  }

  // Rückmeldung zu den gemeinsamen Katalogdaten nach dem Speichern (r.meta kommt vom Server)
  function metaToast(m, isNew) {
    if (!m) return '';
    if (m.mode === 'proposed') return isNew
      ? ' Es wurden vorhandene Katalogdaten verknüpft; Ihre abweichenden Angaben warten als Änderungsvorschlag auf Bestätigung durch eine andere Schule.'
      : ' Die Änderung der Katalogdaten wartet auf Bestätigung durch eine andere Schule; bis dahin gelten die bisherigen Werte.';
    if (m.mode === 'linked') return ' Es wurden vorhandene Katalogdaten verknüpft.';
    if (m.mode === 'updated' && Number(m.copies) > 1) return ` Die Katalogdaten wurden für ${m.copies} Exemplare geändert.`;
    return '';
  }

  function itemDialog(item, onSaved) {
    const isNew = !item;
    const it = item || { itemType: TYPES.book ? 'book' : (creatableKinds('')[0] || [''])[0], status: 'active' };
    const cfg = state.me.settings;
    const f = {};
    const fld = {};
    let coverId = it.coverId || null;
    let metaSource = it.metaSource || null;
    let sources = [];
    const tx = (max, v, extra) => h('input', Object.assign({ type: 'text', maxlength: String(max), value: v === undefined || v === null ? '' : String(v) }, extra || {}));
    const setLabel = (fieldEl, text) => { fieldEl.querySelector('label').textContent = text; };

    // ---- Gemeinsame Katalogdaten: Titel, Autor, Beschreibung und Bild stehen einmal im Katalogsatz; Exemplare verweisen darauf.
    const scopeName = 'mscope' + (++state.seq);
    const scopeAll = h('input', { type: 'radio', name: scopeName, value: 'all', checked: true });
    const scopeOne = h('input', { type: 'radio', name: scopeName, value: 'single' });
    const metaNote = h('div', { class: 'field full metanote', role: 'note', hidden: true });
    function drawMetaNote() {
      clear(metaNote);
      metaNote.hidden = true;
      if (isNew || !MEDIA_TYPES.includes(f.itemType.value) || !it.metaId) return;
      const copies = Number(it.metaCopies) || 1;
      const other = Number(it.metaOtherCopies) || 0;
      const lines = [];
      if (it.metaShared) {
        lines.push(h('p', null, h('strong', null, 'Gemeinsame Katalogdaten: '),
          copies > 1 ? `Titel, Autor, Beschreibung und Bild gelten für ${copies} Exemplare${other ? `, ${other} davon an anderen Schulen` : ''}.` : 'Titel, Autor, Beschreibung und Bild werden nur einmal gespeichert und stehen allen Schulen zur Verfügung.'));
        if (other > 0 && cfg.metaReview && !isAdmin()) lines.push(h('p', null, 'Änderungen an diesen Angaben werden den Bibliotheksadmins der anderen Schulen zur Bestätigung vorgelegt. Bis dahin gelten die bisherigen Werte. Standort, Zustand und Bemerkung gelten nur für dieses Exemplar und werden sofort gespeichert.'));
        else if (other > 0) lines.push(h('p', null, 'Änderungen gelten sofort auch für die Exemplare der anderen Schulen.'));
      } else if (copies > 1) {
        lines.push(h('p', null, h('strong', null, 'Dieser Titel ist ' + copies + '× vorhanden. '), 'Änderungen an Titel, Autor, Beschreibung und Bild gelten für:'),
          h('label', { class: 'check' }, scopeAll, `alle ${copies} Exemplare`),
          h('label', { class: 'check' }, scopeOne, 'nur dieses Exemplar (es bekommt eigene Katalogdaten)'));
      }
      if (it.metaPending) lines.push(h('p', null, badge('Änderung wartet', 'warn'), ' Ihre Schule hat für diesen Titel bereits einen Änderungsvorschlag offen. Ein neuer Vorschlag ersetzt ihn.'));
      if (!lines.length) return;
      metaNote.append(...lines);
      metaNote.hidden = false;
    }

    f.itemType = select(creatableKinds(isNew ? '' : it.itemType), it.itemType, () => labels());
    f.status = select(Object.entries(STATUS), it.status || 'active', null);
    f.title = tx(300, it.title);
    f.creator = tx(200, it.creator);
    f.isbn = tx(30, it.isbn);
    f.issn = tx(20, it.issn);
    f.ean = tx(20, it.ean, { inputmode: 'numeric' });
    f.publisher = tx(200, it.publisher);
    f.pubYear = tx(4, it.pubYear, { inputmode: 'numeric' });
    f.edition = tx(120, it.edition);
    f.series = tx(200, it.series);
    f.pages = tx(80, it.pages);
    f.language = tx(40, it.language);
    f.subjects = tx(500, it.subjects);
    f.description = h('textarea', { maxlength: '4000', value: it.description || '' });
    f.serialNo = tx(80, it.serialNo);
    const catDl = 'cats' + (++state.seq);
    f.category = tx(80, it.category, { list: catDl, autocomplete: 'off' });
    const catList = h('datalist', { id: catDl });
    f.acquiredYear = h('input', { type: 'number', min: '1900', max: '2100', value: isNew ? String(new Date().getFullYear()) : (it.acquiredYear || '') });
    f.group = h('select', { 'aria-label': 'Gruppe' }, h('option', { value: '' }, '(keine Gruppe)'));
    let groupsLoaded = false;
    let cats = [];
    f.location = tx(120, it.location);
    f.condition = tx(120, it.itemCondition);
    f.notes = h('textarea', { maxlength: '1000', value: it.notes || '' });
    // Freigaben: bei neuen Medien sind beide Häkchen zunächst NICHT gesetzt
    f.loanable = h('input', { type: 'checkbox', checked: !!it.loanable });
    f.bookable = h('input', { type: 'checkbox', checked: !!it.bookable });
    const ownInvNo = isAdmin(); // eigene Inventarnummern vergibt nur der Schulträger; Schulen bekommen sie nach dem Muster der Grundart
    f.invNo = tx(40, '', ownInvNo ? { autocapitalize: 'characters' } : { disabled: true, placeholder: 'wird automatisch vergeben', 'aria-readonly': 'true' });
    f.copies = h('input', { type: 'number', min: '1', max: '200', value: '1' });
    f.invSeries = h('select', { 'aria-label': 'Nummernkreis' }, h('option', { value: '' }, 'Automatisch'));
    let invSeriesAll = [];

    fld.creator = field('Autor', f.creator);
    fld.isbn = field('ISBN', f.isbn);
    fld.issn = field('ISSN', f.issn);
    fld.ean = field('EAN / Barcode', f.ean);
    fld.serial = field('Seriennummer', f.serialNo);
    fld.publisher = field('Verlag', f.publisher);
    fld.pubYear = field('Erscheinungsjahr', f.pubYear);
    fld.edition = field('Auflage', f.edition);
    fld.series = field('Reihe', f.series);
    fld.pages = field('Seiten', f.pages);
    fld.language = field('Sprache', f.language);
    fld.acquired = field('Anschaffungsjahr', f.acquiredYear, isNew ? 'Teil der automatischen Inventarnummer (z. B. TA24-0001 = Tablet, angeschafft 2024).' : null);
    fld.group = field('Gruppe', f.group, 'Mehrere Geräte zu einer Gruppe (z. B. Tablet-Koffer) zusammenfassen – sie lassen sich dann gemeinsam an eine Klasse ausleihen.');
    fld.group.hidden = true; // erst sichtbar, wenn die Gruppen geladen sind
    fld.category = field('Kategorie / Fach', f.category, 'Wird beim Stöbern als Rubrik angezeigt. Auswahl oder neuen Namen eintippen.');
    fld.category.append(catList);
    fld.invNo = ownInvNo ? field('Inventarnummer (optional)', f.invNo, 'Leer lassen = automatische, schulübergreifend eindeutige Nummer.', 'full') : field('Inventarnummer', f.invNo, 'Wird automatisch nach dem Muster des Schulträgers vergeben.', 'full');
    fld.copies = field('Anzahl Exemplare', f.copies, 'Jedes Exemplar erhält eine eigene Inventarnummer.');
    fld.invSeries = field('Nummernkreis', f.invSeries, 'Automatisch: der Kreis der gewählten Kategorie, sonst das Muster der Grundart.', 'full');
    fld.invSeries.hidden = true; // nur sichtbar, wenn der Schulträger für diese Grundart weitere Nummernkreise angelegt hat
    const itemTenant = isNew ? '' : String(it.tenantId || '');
    const fillCats = () => { clear(catList); uniqueNames(cats, f.itemType.value).forEach((n) => catList.append(h('option', { value: n }))); };
    const fillSeries = () => {
      const keep = f.invSeries.value;
      clear(f.invSeries);
      f.invSeries.append(h('option', { value: '' }, 'Automatisch'));
      const list = invSeriesAll.filter((x) => x.itemType === f.itemType.value);
      list.forEach((x) => f.invSeries.append(h('option', { value: String(x.id) }, `${x.name} (${x.pattern})`)));
      if (list.some((x) => String(x.id) === keep)) f.invSeries.value = keep;
      fld.invSeries.hidden = !isNew || !list.length;
    };
    Promise.all([loadCategories(itemTenant).catch(() => []), loadGroups(itemTenant).catch(() => null)]).then(([c, gs]) => {
      cats = c; fillCats();
      if (!gs) return;
      gs.forEach((g) => f.group.append(h('option', { value: String(g.id) }, `${g.name} (${g.code})` + (g.visible === false ? ' – nicht sichtbar' : ''))));
      if (it.groupId && !gs.some((g) => g.id === it.groupId)) f.group.append(h('option', { value: String(it.groupId) }, it.groupName || 'aktuelle Gruppe'));
      f.group.value = it.groupId ? String(it.groupId) : '';
      groupsLoaded = true; fld.group.hidden = false;
    });
    // Vorschau der nächsten Inventarnummer nach Muster (nur beim Anlegen)
    let prevSeq = 0;
    async function updateInvPreview() {
      if (!isNew) return;
      const hint = fld.invNo.querySelector('.hint');
      if (ownInvNo && f.invNo.value.trim()) { hint.textContent = 'Die eigene Nummer wird unverändert verwendet. Sie muss schulübergreifend eindeutig sein.'; return; }
      const my = ++prevSeq;
      const copies = Math.max(1, Math.min(200, Number(f.copies.value) || 1));
      try {
        const r = await api('GET', '/api/inventory/preview?' + qs({ type: f.itemType.value, year: f.acquiredYear.value, copies: Math.min(copies, 3), category: f.category.value.trim(), seriesId: f.invSeries.value }));
        if (my !== prevSeq) return;
        if (!r.ok) { hint.textContent = r.error || ''; return; }
        const n = r.numbers || [];
        const txt = copies === 1 ? n[0] : copies <= 3 ? n.join(', ') : `${n[0]} und folgende (${copies} Exemplare)`;
        hint.textContent = `Nächste Nummer${copies > 1 && copies <= 3 ? 'n' : ''}: ${txt}` + (r.series ? ` – Nummernkreis „${r.series.name}“` : '') + (r.legacy ? ' (fortlaufend, für diesen Typ ist kein Muster hinterlegt)' : '');
      } catch { if (my === prevSeq) hint.textContent = ''; }
    }
    const dPrev = debounce(updateInvPreview, 300);
    [f.invNo, f.copies, f.acquiredYear, f.category].forEach((x) => x.addEventListener('input', dPrev));
    f.invSeries.addEventListener('change', updateInvPreview);
    if (isNew && can('items.edit')) api('GET', '/api/inventory/series').then((r) => { invSeriesAll = r.series || []; fillSeries(); updateInvPreview(); }).catch(() => { /* ohne Nummernkreise weiterarbeiten */ });
    fld.subjects = field('Schlagwörter', f.subjects, 'Mehrere Begriffe mit Semikolon trennen.', 'full');
    fld.description = field('Zusammenfassung / Klappentext', f.description, 'Kurze Inhaltsangabe des Werks (bis 4000 Zeichen). Sie erscheint im Katalog und im Stöbern und kann vom Metadaten-Manager vorgeschlagen werden.', 'full');

    // ---- Schäden (Schadenmatrix der Schule): Häkchen je Schadenart
    const dmg = { loaded: false, options: [], checked: new Set(), auto: false, seq: 0, open: null };
    const dmgBox = h('div', { class: 'dmgbox' });
    const dmgHint = h('div', { class: 'hint', 'aria-live': 'polite' });
    const dmgBlocking = () => dmg.options.some((o) => dmg.checked.has(o.id) && o.blocksUse);
    function dmgChanged() {
      const blocking = dmgBlocking();
      dmgHint.textContent = blocking ? BLOCKING_HINT : '';
      if (it.loaned) return; // ausgeliehene Medien: der Status ändert sich erst nach der Rückgabe
      if (blocking && f.status.value === 'active') { f.status.value = 'defect'; dmg.auto = true; }
      else if (!blocking && dmg.auto && f.status.value === 'defect') { f.status.value = 'active'; dmg.auto = false; }
    }
    async function loadDamages() {
      if (!can('items.edit')) return;
      const my = ++dmg.seq;
      const t = f.itemType.value;
      try {
        let options;
        let open = null;
        if (!isNew) {
          if (!dmg.open) dmg.open = await api('GET', `/api/items/${encodeURIComponent(it.invNo)}/damages`);
          open = dmg.open;
        }
        if (open && t === it.itemType) options = open.options.slice();
        else {
          options = (await api('GET', '/api/damage-types?' + qs({ type: t }))).types.slice();
          if (open) open.options.forEach((o) => { if (open.open.some((x) => x.damageTypeId === o.id) && !options.some((p) => p.id === o.id)) options.push(o); });
        }
        if (my !== dmg.seq) return;
        if (open && !dmg.loaded) open.open.forEach((x) => { if (x.damageTypeId) dmg.checked.add(x.damageTypeId); });
        dmg.options = options;
        dmg.checked = new Set([...dmg.checked].filter((id) => options.some((o) => o.id === id)));
        dmg.loaded = true;
        clear(dmgBox);
        if (!options.length) dmgBox.append(h('p', { class: 'muted' }, NO_DAMAGE_TYPES));
        else dmgBox.append(damageChecklist(options, dmg.checked, dmgChanged));
      } catch (e) {
        if (my !== dmg.seq) return;
        dmg.loaded = false;
        clear(dmgBox); dmgBox.append(h('p', { class: 'form-error' }, 'Die Schadenarten konnten nicht geladen werden: ' + e.message));
      }
    }
    const fldDamage = h('div', { class: 'field full', role: 'group', 'aria-labelledby': 'dmg-label-' + state.seq },
      h('label', { id: 'dmg-label-' + state.seq }, 'Schäden'), dmgBox, dmgHint);
    fldDamage.hidden = !can('items.edit');

    // ---- Katalogdaten aus Bibliotheksverbünden (SRU / Z39.50), Open Library und Google Books; "Alle Quellen" führt die Treffer zusammen
    const metaAvail = cfg.metadataEnabled && can('items.edit');
    const metaBody = h('div', { class: 'metabody' });
    const metaWrap = h('details', { class: 'field full metabox', open: isNew, hidden: true },
      h('summary', null, 'Katalogdaten holen (Bibliotheksverbünde, Open Library, Google Books)'), metaBody);
    const srcSel = h('select', { 'aria-label': 'Quelle' });
    const modeSel = select([['auto', 'Automatisch erkennen'], ['isbn', 'ISBN'], ['issn', 'ISSN'], ['ean', 'EAN / Barcode'], ['title', 'Titel / Stichwort']], 'auto', null, { 'aria-label': 'Suche nach' });
    const qIn = h('input', { type: 'search', placeholder: 'ISBN, ISSN, EAN oder Titel …', 'aria-label': 'Suchbegriff', autocomplete: 'off', value: it.isbn || it.issn || it.ean || '' });
    const authorIn = h('input', { type: 'text', placeholder: 'Autor (optional, nur bei Titelsuche)', 'aria-label': 'Autor', autocomplete: 'off' });
    const metaBtn = h('button', { class: 'btn', type: 'button', onclick: () => runSearch() }, 'Suchen');
    const metaOut = h('div', { class: 'metaout', 'aria-live': 'polite' });
    qIn.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); runSearch(); } });
    authorIn.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); runSearch(); } });

    function refreshSources() {
      const t = f.itemType.value;
      const list = sources.filter((s) => !s.types || !s.types.length || s.types.includes(t));
      clear(srcSel);
      list.forEach((s) => srcSel.append(h('option', { value: s.id }, s.label)));
      metaBtn.disabled = !list.length;
      if (!list.length) { clear(metaOut); metaOut.dataset.noSource = '1'; metaOut.append(h('p', { class: 'muted' }, sources.length ? 'Für diese Grundart ist keine Katalogquelle eingerichtet.' : 'Es ist keine Katalogquelle eingerichtet.')); }
      else if (metaOut.dataset.noSource) { delete metaOut.dataset.noSource; clear(metaOut); }   // Hinweis vom ersten Aufruf (Quellen noch nicht geladen) wieder entfernen
    }
    metaBody.append(
      h('div', { class: 'metarow' }, srcSel, modeSel),
      h('div', { class: 'metarow' }, qIn, authorIn, metaBtn),
      metaOut);

    async function runSearch(refresh) {
      const q = qIn.value.trim();
      if (q.length < 2) { clear(metaOut); metaOut.append(h('p', { class: 'form-error' }, 'Bitte mindestens 2 Zeichen eingeben.')); return; }
      if (!srcSel.value) return;
      metaBtn.disabled = true;
      clear(metaOut); metaOut.append(h('p', { class: 'muted' }, refresh === true ? 'Der Katalog wird erneut befragt …' : 'Suche läuft …'));
      try {
        const r = await api('POST', '/api/meta/search', { source: srcSel.value, itemType: f.itemType.value, mode: modeSel.value, query: q, author: authorIn.value.trim(), refresh: refresh === true });
        clear(metaOut);
        const c = r.cache || {};
        // Sammelsuche: Quellen, die nicht geantwortet haben, werden genannt; die übrigen liefern trotzdem
        const warns = (r.warnings || []).filter((w) => w && w.message);
        const warnLine = warns.length ? h('p', { class: 'hint' }, 'Nicht alle Quellen haben geantwortet: ' + warns.map((w) => `${w.label || w.source}: ${w.message}`).join(' · ')) : null;
        if (c.offline) metaOut.append(h('p', { class: 'form-error' }, c.message || 'Der Katalog ist gerade nicht erreichbar. Angezeigt werden gespeicherte Daten.'));
        if (!r.records.length) {
          metaOut.append(h('p', { class: 'muted' }, c.only ? 'Im Zwischenspeicher gibt es dazu nichts. Wählen Sie eine Katalogquelle, um beim Verbund zu suchen.' : srcSel.value === '_all' ? 'Keine Treffer in den befragten Quellen. Versuchen Sie die ISBN/EAN oder weniger Suchbegriffe.' : 'Keine Treffer. Versuchen Sie eine andere Quelle, die ISBN/EAN oder weniger Suchbegriffe.'));
          if (warnLine) metaOut.append(warnLine);
          return;
        }
        const count = r.total > r.records.length ? `${r.total} Treffer, die ersten ${r.records.length} werden angezeigt.` : `${r.records.length} Treffer.`;
        const fromCache = c.hit && !c.offline;
        metaOut.append(h('p', { class: 'muted' }, count + (c.only ? ' Aus dem Zwischenspeicher (kein Abruf beim Verbund).' : fromCache ? ' Aus dem Zwischenspeicher – ohne Abruf beim Verbund.' : '')));
        if (warnLine) metaOut.append(warnLine);
        if (c.refreshable && !c.only) metaOut.append(h('p', null, h('button', { class: 'btn small', type: 'button', onclick: () => runSearch(true) }, 'Erneut beim Katalog abrufen')));
        metaOut.append(h('div', { class: 'metalist' }, r.records.map(recordCard)));
      } catch (e) { clear(metaOut); metaOut.append(h('p', { class: 'form-error' }, e.message)); } finally { metaBtn.disabled = false; }
    }
    // Gespeicherte Daten zu einer eben eingegebenen ISBN/ISSN/EAN anbieten (nur bei neuen Medien ohne Titel, ohne Netzzugriff)
    const cacheLookup = debounce(async (input) => {
      if (!isNew || !metaAvail || !cfg.cacheEnabled || f.title.value.trim()) return;
      const q = input.value.trim();
      if (q.length < 8 || input.closest('.field').hidden) return;
      try {
        const r = await api('POST', '/api/meta/search', { source: '_cache', itemType: f.itemType.value, mode: 'auto', query: q });
        if (!r.records.length || f.title.value.trim()) return;
        metaWrap.open = true;
        clear(metaOut);
        metaOut.append(h('p', { class: 'muted' }, 'Zu dieser Nummer sind Daten gespeichert – Sie müssen sie nicht erneut eingeben:'), h('div', { class: 'metalist' }, r.records.map(recordCard)));
      } catch { /* der Hinweis ist nur eine Hilfe */ }
    }, 400);
    [f.isbn, f.issn, f.ean].forEach((x) => x.addEventListener('input', () => cacheLookup(x)));
    function recordCard(r) {
      const ids = joinNice([r.isbn && 'ISBN ' + r.isbn, r.issn && 'ISSN ' + r.issn, r.ean && 'EAN ' + r.ean]);
      return h('div', { class: 'metacard' },
        h('div', { class: 'mc-main' }, h('strong', null, r.title || '(ohne Titel)'),
          h('span', { class: 'sub' }, joinNice([r.creator, r.publisher, r.pubYear, r.edition])),
          ids ? h('span', { class: 'sub mono' }, ids) : null,
          Array.isArray(r.sources) && r.sources.length ? h('span', { class: 'sub' }, (r.sources.length > 1 ? 'Zusammengeführt aus: ' : 'Quelle: ') + r.sources.join(', ')) : null,
          r.owned > 0 ? badge(`bereits ${r.owned}× im Bestand`, 'warn') : null,
          r.fromCache ? badge(r.cacheOrigin === 'manual' ? 'gemeinsame Katalogdaten' + (r.catalogCopies ? ` · ${r.catalogCopies}× vorhanden` : '') : 'aus Zwischenspeicher' + (r.cachedAt ? ' · ' + fmtDate(r.cachedAt) : ''), 'ok') : null,
          r.fromCache && r.cacheStale ? badge('evtl. veraltet', 'warn') : null),
        h('button', { class: 'btn small primary', type: 'button', onclick: () => applyRecord(r) }, 'Übernehmen'));
    }
    function applyRecord(r) {
      const put = (input, v) => { if (v !== undefined && v !== null && String(v) !== '') input.value = String(v); };
      put(f.title, r.title); put(f.creator, r.creator); put(f.isbn, r.isbn); put(f.issn, r.issn); put(f.ean, r.ean);
      put(f.publisher, r.publisher); put(f.pubYear, r.pubYear); put(f.edition, r.edition); put(f.series, r.series);
      put(f.pages, r.pages); put(f.language, r.language); put(f.subjects, r.subjects); put(f.description, r.description);
      if (r.metaSource) metaSource = String(r.metaSource);
      toast('Daten übernommen – bitte kurz prüfen.');
      if (!coverId && r.coverId) { coverId = r.coverId; drawCover(); } // das Bild wurde schon einmal gewählt
      else if (!coverId && cfg.imagesEnabled) suggestImages(false); // erste Katalogisierung: Auswahl anbieten
      else if (!coverId && cfg.coversEnabled) findCover(true);
    }

    // ---- Titelbild
    const textSearch = h('input', { type: 'checkbox' });
    const coverBox = h('div', { class: 'coverbox' });
    const sugBox = h('div', { class: 'sugbox', hidden: true });
    const fileIn = h('input', { type: 'file', accept: 'image/jpeg,image/png,image/webp,image/gif', hidden: true });
    fileIn.addEventListener('change', async () => {
      const file = fileIn.files[0]; fileIn.value = '';
      if (!file) return;
      try {
        const data = await prepareImage(file);
        const r = await api('POST', '/api/images', { data, source: 'upload' });
        coverId = r.imageId; drawCover(); toast('Bild übernommen.');
      } catch (e) { toast(e.message, true); }
    });
    async function findCover(silent) {
      const media = MEDIA_TYPES.includes(f.itemType.value);
      if (!cfg.coversEnabled || !media) return;
      try {
        const r = await api('POST', '/api/meta/cover', { itemType: f.itemType.value, isbn: f.isbn.hidden ? '' : f.isbn.value, ean: f.ean.value, title: f.title.value, creator: f.creator.value, textSearch: textSearch.checked });
        if (r.found) { const up = await storeRemoteImage(r); coverId = up.imageId; drawCover(); if (!silent) toast('Cover gefunden' + (r.source ? ` (${r.source})` : '') + '.'); }
        else if (!silent) toast('Kein passendes Cover gefunden. Sie können ein Bild hochladen.', true);
      } catch (e) { if (!silent) toast(e.message, true); }
    }
    // ---- Bildauswahl (Open Library, Google Books, Amazon u. a.): mehrere Vorschläge ansehen und eines übernehmen
    const sugQuery = h('input', { type: 'search', maxlength: '200', autocomplete: 'off', 'aria-label': 'Suchbegriff für die Bildersuche' });
    const sugStatus = h('div', { class: 'sug-status', 'aria-live': 'polite' });
    const sugGrid = h('div', { class: 'sug-grid' });
    let sugSeq = 0;
    sugQuery.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); suggestImages(true); } });
    sugBox.append(
      h('div', { class: 'sug-head' }, h('strong', null, 'Bildvorschläge'),
        h('button', { class: 'btn small ghost', type: 'button', onclick: () => { sugSeq++; sugBox.hidden = true; } }, 'Schließen')),
      h('div', { class: 'metarow' }, sugQuery, h('button', { class: 'btn small', type: 'button', onclick: () => suggestImages(true) }, 'Neu suchen')),
      sugStatus, sugGrid,
      h('p', { class: 'hint' }, 'Die Bilder stammen von Open Library, Google Books und Amazon und können urheberrechtlich geschützt sein. Bitte übernehmen Sie nur Bilder, die Sie verwenden dürfen. Über „Quelle“ sehen Sie, woher ein Bild kommt. Nicht jede Quelle hat zu jedem Titel ein Bild; ein eigener Suchbegriff (z. B. Titel und Autor) findet oft weitere.'));
    async function suggestImages(useQuery) {
      const my = ++sugSeq;
      sugBox.hidden = false;
      clear(sugGrid); clear(sugStatus);
      sugStatus.append(h('span', { class: 'muted' }, 'Bilder werden gesucht …'));
      const body = { itemType: f.itemType.value, isbn: fld.isbn.hidden ? '' : f.isbn.value, ean: fld.ean.hidden ? '' : f.ean.value, title: f.title.value, creator: f.creator.value };
      if (useQuery === true && sugQuery.value.trim()) body.query = sugQuery.value.trim();
      try {
        const r = await api('POST', '/api/meta/image-candidates', body);
        if (my !== sugSeq) return;
        sugQuery.value = r.query || '';
        clear(sugStatus);
        const chips = h('div', { class: 'sug-providers' });
        r.providers.forEach((pv) => {
          if (pv.state === 'notconfigured') return;
          chips.append(pv.state === 'ok' ? badge(`${pv.label}: ${pv.count}`, pv.count ? 'ok' : '') : h('span', { class: 'badge bad', title: pv.message || '' }, `${pv.label}: Fehler`));
        });
        sugStatus.append(chips);
        const failed = r.providers.filter((pv) => pv.state === 'error');
        if (failed.length) sugStatus.append(h('p', { class: 'hint' }, failed.map((pv) => `${pv.label}: ${pv.message || 'nicht erreichbar'}`).join(' · ')));
        if (!r.candidates.length) { sugStatus.append(h('p', { class: 'muted' }, 'Keine Bilder gefunden. Ändern Sie den Suchbegriff oder laden Sie ein Bild hoch.')); return; }
        r.candidates.forEach((c) => {
          const img = h('img', { src: `/api/meta/image-candidates/${encodeURIComponent(c.token)}/thumb`, alt: '', decoding: 'async' });
          img.addEventListener('error', () => img.replaceWith(h('span', { class: 'sug-nothumb' }, 'keine Vorschau')), { once: true });
          const size = c.width && c.height ? `${c.width} × ${c.height}` : '';
          const src = /^https?:\/\//.test(c.pageUrl || '') ? h('a', { href: c.pageUrl, target: '_blank', rel: 'noopener noreferrer' }, 'Quelle') : null;
          const btn = h('button', { class: 'sug-pick', type: 'button', 'aria-label': `Dieses Bild übernehmen (${c.providerLabel}${c.host ? ', ' + c.host : ''})`, onclick: () => pickImage(c) }, img);
          sugGrid.append(h('div', { class: 'sug-item' }, btn, h('div', { class: 'sug-cap' }, h('span', null, joinNice([c.providerLabel, size])), src)));
        });
      } catch (e) { if (my === sugSeq) { clear(sugStatus); sugStatus.append(h('p', { class: 'form-error' }, e.message)); } }
    }
    async function pickImage(c) {
      const btns = sugGrid.querySelectorAll('button');
      btns.forEach((b) => { b.disabled = true; });
      try {
        const r = await api('POST', '/api/meta/image-pick', { token: c.token });
        const up = await storeRemoteImage(r);
        coverId = up.imageId; sugSeq++; sugBox.hidden = true; drawCover();
        toast(r.usedThumbnail ? 'Bild übernommen – nur in Vorschaugröße, das Original war nicht abrufbar.' : 'Bild übernommen.');
      } catch (e) { toast(e.message, true); btns.forEach((b) => { b.disabled = false; }); }
    }
    function drawCover() {
      clear(coverBox);
      const media = MEDIA_TYPES.includes(f.itemType.value);
      const acts = h('div', { class: 'cover-actions' });
      if (cfg.imagesEnabled && can('items.edit')) {
        acts.append(h('button', { class: 'btn small', type: 'button', onclick: () => suggestImages(false) }, 'Bilder vorschlagen …'));
      } else if (cfg.coversEnabled && media) {
        acts.append(h('button', { class: 'btn small', type: 'button', onclick: async (ev) => { const b = ev.currentTarget; b.disabled = true; try { await findCover(false); } finally { b.disabled = false; } } }, 'Cover suchen'),
          h('label', { class: 'check' }, textSearch, 'auch nach Titel suchen (ungenauer)'));
      }
      acts.append(h('button', { class: 'btn small', type: 'button', onclick: () => fileIn.click() }, 'Bild hochladen …'));
      if (coverId) acts.append(h('button', { class: 'btn small', type: 'button', onclick: () => { coverId = null; drawCover(); } }, 'Entfernen'));
      coverBox.append(coverImg(coverId, f.itemType.value, 'large'), acts, fileIn);
    }

    function labels() {
      const t = f.itemType.value;
      const media = MEDIA_TYPES.includes(t);
      setLabel(fld.creator, CREATOR_LABEL[t] || 'Autor');
      fld.isbn.hidden = t !== 'book';
      fld.issn.hidden = t !== 'magazine';
      fld.ean.hidden = !media;
      fld.serial.hidden = media;
      setLabel(fld.publisher, t === 'cd' ? 'Label' : 'Verlag');
      setLabel(fld.edition, t === 'magazine' ? 'Ausgabe' : 'Auflage');
      setLabel(fld.pages, t === 'cd' ? 'Spieldauer / Umfang' : (t === 'magazine' ? 'Umfang' : 'Seiten'));
      [fld.publisher, fld.pubYear, fld.edition, fld.series, fld.pages, fld.language, fld.subjects, fld.description].forEach((x) => { x.hidden = !media; });
      metaWrap.hidden = !(media && metaAvail);
      if (metaAvail) refreshSources();
      fillCats();
      fillSeries();
      updateInvPreview();
      drawCover();
      drawMetaNote();
      loadDamages();
    }

    const body = h('div', { class: 'form-grid' },
      field('Grundart', f.itemType), field('Status', f.status),
      isNew ? [fld.acquired, fld.copies, fld.invSeries, fld.invNo] : null, // Nummernvergabe gehört zur Grundart: ganz oben, damit die Vorschau sichtbar bleibt
      metaWrap, metaNote,
      field('Titel / Bezeichnung', f.title, null, 'full'), fld.creator, fld.isbn, fld.issn, fld.ean, fld.serial,
      fld.publisher, fld.pubYear, fld.edition, fld.series, fld.pages, fld.language, fld.subjects, fld.description,
      fld.category, fld.group, isNew ? null : fld.acquired, field('Standort', f.location), field('Zustand', f.condition),
      h('div', { class: 'field' }, h('label', null, 'Ausleihe'), h('label', { class: 'check' }, f.loanable, 'Ausleihbar'), h('div', { class: 'hint' }, 'Nur ausleihbare Medien können ausgeliehen und vorgemerkt werden. Neue Medien sind zunächst nicht ausleihbar.')),
      h('div', { class: 'field' }, h('label', null, 'Kalender'), h('label', { class: 'check' }, f.bookable, 'Reservierbar (im Kalender)'), h('div', { class: 'hint' }, 'Lehrkräfte können das Medium dann stundenweise reservieren. Neue Medien sind zunächst nicht reservierbar.')),
      fldDamage,
      field('Bemerkung', f.notes, null, 'full'),
      h('div', { class: 'field full' }, h('label', null, 'Titelbild'), coverBox, sugBox));
    labels();
    if (metaAvail) api('GET', '/api/meta/sources').then((r) => { sources = r.sources || []; refreshSources(); }).catch((e) => { clear(metaOut); metaOut.append(h('p', { class: 'form-error' }, e.message)); });

    modal({
      title: isNew ? 'Neues Medium' : `Medium bearbeiten (${it.invNo})`, body, wide: true,
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Speichern', kind: 'primary',
        onClick: async (x) => {
          const media = MEDIA_TYPES.includes(f.itemType.value);
          const v = (name, key) => (fld[name].hidden ? '' : f[key].value);
          const payload = {
            itemType: f.itemType.value, status: f.status.value, title: f.title.value, creator: f.creator.value,
            isbn: v('isbn', 'isbn'), issn: v('issn', 'issn'), ean: v('ean', 'ean'), serialNo: v('serial', 'serialNo'),
            publisher: v('publisher', 'publisher'), pubYear: v('pubYear', 'pubYear'), edition: v('edition', 'edition'), series: v('series', 'series'),
            pages: v('pages', 'pages'), language: v('language', 'language'), subjects: v('subjects', 'subjects'), description: v('description', 'description'),
            category: f.category.value, location: f.location.value, condition: f.condition.value, notes: f.notes.value,
            loanable: f.loanable.checked, bookable: f.bookable.checked, coverId, metaSource: media ? metaSource : null,
            acquiredYear: f.acquiredYear.value,
          };
          if (!isNew && it.metaId) { payload.metaVersion = it.metaVersion; payload.metaScope = scopeOne.checked ? 'single' : 'all'; }
          if (groupsLoaded) payload.groupId = f.group.value;
          if (dmg.loaded) payload.damageIds = [...dmg.checked]; // nur senden, wenn die Liste geladen wurde (sonst bleiben vorhandene Schäden unberührt)
          if (isNew) {
            if (ownInvNo) payload.invNo = f.invNo.value;
            payload.copies = Number(f.copies.value) || 1; payload.seriesId = f.invSeries.value;
            const r = await api('POST', '/api/items', payload);
            toast((r.created.length === 1 ? `Angelegt: ${r.created[0]}` : `${r.created.length} Exemplare angelegt (${r.created[0]} … ${r.created[r.created.length - 1]})`) + (r.status === 'defect' ? ' – als defekt markiert.' : '') + metaToast(r.meta, true));
          } else {
            const r = await api('PUT', '/api/items/' + encodeURIComponent(it.invNo), payload);
            toast((r && r.cancelledBookings ? `Gespeichert. ${r.cancelledBookings} Kalender-Reservierung(en) wurden storniert.` : 'Gespeichert.') + (r && r.status === 'defect' && it.status !== 'defect' ? ' Das Medium ist als defekt markiert.' : '') + metaToast(r && r.meta));
          }
          x.close(); onSaved();
        },
      }],
    });
  }

  async function showHistory(inv) {
    const d = await api('GET', `/api/items/${encodeURIComponent(inv)}/history`);
    modal({
      title: 'Ausleihhistorie ' + inv, wide: true,
      body: d.loans.length ? h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, 'Entleiher'), h('th', null, 'Ausgeliehen'), h('th', null, 'Fällig'), h('th', null, 'Zurück'), h('th', null, 'Verlängert'))),
        h('tbody', null, d.loans.map((l) => h('tr', null, h('td', null, l.borrower, h('span', { class: 'sub' }, 'von ' + l.lentBy)), h('td', null, fmtDateTime(l.loanDate)), h('td', null, fmtDate(l.dueDate)), h('td', null, l.returnDate ? fmtDateTime(l.returnDate) : badge('offen', 'warn')), h('td', null, String(l.renewals))))))) : emptyBox('Noch nie ausgeliehen.'),
      actions: [{ label: 'Schließen', onClick: (x) => x.close() }],
    });
  }

  async function readFileText(file) {
    const buf = await file.arrayBuffer();
    try { return new TextDecoder('utf-8', { fatal: true }).decode(buf); } catch { return new TextDecoder('windows-1252').decode(buf); }
  }
  function downloadText(name, text) {
    const url = URL.createObjectURL(new Blob(['﻿' + text], { type: 'text/csv;charset=utf-8' }));
    const a = h('a', { href: url, download: name });
    document.body.append(a); a.click(); a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 2000);
  }
  function importDialog(onDone) {
    let text = '';
    const file = h('input', { type: 'file', accept: '.csv,.txt,text/csv', onchange: async (e) => { text = e.target.files[0] ? await readFileText(e.target.files[0]) : ''; out.replaceChildren(); } });
    const out = h('div');
    const show = (r) => {
      fill(out, r.ok ? h('p', null, badge(r.dryRun ? `Prüfung OK: ${r.count} Medien können importiert werden.` : `${r.count} Medien importiert.`, 'ok'))
        : h('div', null, h('p', null, badge(`${r.errorCount} Fehler – es wurde nichts importiert.`, 'bad')), h('ul', null, r.errors.map((er) => h('li', null, (er.line ? `Zeile ${er.line}: ` : '') + er.message)))));
    };
    modal({
      title: 'Bestand importieren (CSV)', wide: true,
      body: h('div', null,
        h('p', null, 'Spalten (erste Zeile = Überschriften): ', h('code', null, 'Inventarnummer; Grundart; Titel; Autor/Hersteller; ISBN; ISSN; EAN; Verlag; Erscheinungsjahr; Auflage; Reihe; Seiten; Sprache; Schlagwörter; Beschreibung; Ausleihbar; Reservierbar; Seriennummer; Kategorie; Anschaffungsjahr; Gruppe; Standort; Zustand; Bemerkung; Status'), '. Typ: ' + Object.values(TYPES).join(', ') + ' (Bezeichnung der Grundart). Pflicht sind Typ und Titel; alle anderen Spalten sind optional (Spalten, die fehlen, dürfen weggelassen werden). ' + (isAdmin() ? 'Ohne Inventarnummer wird automatisch eine nach dem Muster der Grundart vergeben (Anschaffungsjahr leer = laufendes Jahr, z. B. TA25-0001).' : 'Die Spalte Inventarnummer bleibt leer: Eigene Nummern vergibt nur der Schulträger; die Anwendung vergibt sie nach dem Muster der Grundart (Anschaffungsjahr leer = laufendes Jahr, z. B. TA25-0001).') + ' „Gruppe“ = Name einer Gruppe (z. B. Tablet-Koffer A); sie wird angelegt, falls es sie noch nicht gibt. „Ausleihbar“ und „Reservierbar“ (Kalender) = ja/nein; ohne Angabe sind neue Medien weder ausleihbar noch reservierbar.'),
        h('p', null, h('button', { class: 'btn small', type: 'button', onclick: () => downloadText('vorlage-bestand.csv', 'Inventarnummer;Grundart;Titel;Autor/Hersteller;ISBN;ISSN;EAN;Verlag;Erscheinungsjahr;Auflage;Reihe;Seiten;Sprache;Schlagwörter;Beschreibung;Ausleihbar;Reservierbar;Seriennummer;Kategorie;Anschaffungsjahr;Gruppe;Standort;Zustand;Bemerkung;Status\r\n;Buch;Beispielbuch;Erika Mustermann;978-3-16-148410-0;;;Beispielverlag;2020;1. Auflage;;240 Seiten;Deutsch;Roman;;nein;nein;;Deutsch;2024;;Regal A1;gut;;aktiv\r\n;Zeitschrift;Beispiel-Magazin;Redaktion;;1234-5679;;Beispielverlag;2024;Heft 3;;;Deutsch;;;nein;nein;;Zeitschriften;2024;;Regal B2;gut;;aktiv\r\n;CD;Beispiel-CD;Beispiel-Band;;;;Beispiel-Label;2019;;;;;;;nein;nein;;Musik;2024;;Regal C1;gut;;aktiv\r\n;Tablet;iPad 9. Gen.;Apple;;;;;;;;;;;;ja;ja;SN123456;Tablets;2024;Tablet-Koffer A;Tabletwagen 1;neu;;aktiv\r\n') }, 'Vorlage herunterladen')),
        file, out),
      actions: [{ label: 'Schließen', onClick: (x) => { x.close(); } },
        { label: 'Prüfen', onClick: async () => { if (!text) throw new Error('Bitte zuerst eine Datei wählen.'); show(await api('POST', '/api/items/import', { csv: text, dryRun: true })); } },
        { label: 'Importieren', kind: 'primary', onClick: async () => { if (!text) throw new Error('Bitte zuerst eine Datei wählen.'); const r = await api('POST', '/api/items/import', { csv: text, dryRun: false }); show(r); if (r.ok) { toast(`${r.count} Medien importiert.`); onDone(); } } }],
    });
  }

  // Sammelaktion im Bestand: Kategorie für die gewählten Medien setzen (leer = Kategorie entfernen)
  async function bulkCategoryDialog(invNos, onDone) {
    const cats = await loadCategories('').catch(() => []);
    const dlId = 'bulkcats' + (++state.seq);
    const inp = h('input', { type: 'text', maxlength: '80', list: dlId, autocomplete: 'off', placeholder: 'Kategorie wählen oder neu eintippen' });
    modal({
      title: `Kategorie für ${invNos.length} Medien setzen`,
      body: h('div', null, field('Kategorie', inp, 'Leer lassen = Kategorie entfernen. Neue Namen werden als Kategorie angelegt.'), h('datalist', { id: dlId }, uniqueNames(cats, '').map((n) => h('option', { value: n })))),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Setzen', kind: 'primary',
        onClick: async (x) => {
          const r = await api('POST', '/api/items/category', { invNos, category: inp.value });
          toast((r.category ? `Kategorie „${r.category}“ für ${r.updated} Medien gesetzt.` : `Kategorie bei ${r.updated} Medien entfernt.`) + (r.skipped ? ` ${r.skipped} Medien gehören zu einer anderen Schule und wurden übersprungen.` : ''));
          x.close(); onDone();
        },
      }],
    });
    inp.focus();
  }

  // Freigaben (ausleihbar / reservierbar) für mehrere Medien gemeinsam setzen
  // Medien löschen (Bestand): einzeln aus der Zeile oder mehrere aus der Auswahl. Mit Rückfrage. Was nicht gelöscht werden darf
  // (schon einmal ausgeliehen, andere Schule), bleibt bestehen und wird mit Grund aufgelistet.
  async function deleteItemsDialog(items, onDone) {
    const n = items.length;
    const one = n === 1 ? items[0] : null;
    const text = (one ? `„${one.title}“ (${one.invNo}) wird endgültig gelöscht.` : `${n} ausgewählte Medien werden endgültig gelöscht.`)
      + ' Offene Vormerkungen und künftige Kalender-Reservierungen entfallen. Medien, die schon einmal ausgeliehen waren, werden nicht gelöscht; sie lassen sich im Bestand auf „ausgesondert“ setzen.';
    if (!(await confirmBox(one ? 'Medium löschen' : `${n} Medien löschen`, text, 'Löschen', true))) return;
    let deleted = 0;
    const skipped = [];
    const gone = [];
    try {
      for (let i = 0; i < n; i += 200) {
        const chunk = items.slice(i, i + 200);
        const r = await api('POST', '/api/items/delete', { invNos: chunk.map((x) => x.invNo) });
        const notDone = new Set(r.skipped.map((x) => x.invNo));
        deleted += r.deleted;
        skipped.push(...r.skipped);
        chunk.forEach((x) => { if (!notDone.has(x.invNo)) gone.push(x.invNo); });
      }
    } catch (e) {
      if (gone.length) onDone(gone); // bereits gelöschte Medien trotzdem aus Auswahl und Liste nehmen
      throw e;
    }
    onDone(gone);
    const delTxt = deleted === 1 ? '1 Medium' : `${deleted} Medien`;
    if (!skipped.length) { toast(`${delTxt} gelöscht.`); return; }
    if (one) { toast(skipped[0].reason, true); return; }
    toast(`${delTxt} gelöscht, ${skipped.length} nicht.`, deleted === 0);
    const title = new Map(items.map((x) => [x.invNo, x.title]));
    modal({
      title: skipped.length === 1 ? 'Ein Medium wurde nicht gelöscht' : `${skipped.length} Medien wurden nicht gelöscht`, wide: true,
      body: h('div', null,
        h('p', null, `${deleted} von ${n} Medien wurden gelöscht. Die übrigen bleiben im Bestand:`),
        h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Inventarnr.'), h('th', null, 'Titel'), h('th', null, 'Grund'))),
          h('tbody', null, skipped.map((x) => h('tr', null, h('td', { class: 'mono' }, x.invNo), h('td', null, title.get(x.invNo) || ''), h('td', null, x.reason))))))),
      actions: [{ label: 'Schließen', kind: 'primary', onClick: (m) => m.close() }],
    });
  }

  function bulkFlagsDialog(invNos, onDone) {
    const opts = [['', 'unverändert'], ['yes', 'ja (freigeben)'], ['no', 'nein (sperren)']];
    const loanSel = select(opts, '', () => {}, { 'aria-label': 'Ausleihbar' });
    const bookSel = select(opts, '', () => {}, { 'aria-label': 'Reservierbar' });
    modal({
      title: `Freigaben für ${invNos.length} Medien setzen`,
      body: h('div', { class: 'form-grid' },
        field('Ausleihbar', loanSel, 'Nur ausleihbare Medien können ausgeliehen und vorgemerkt werden. „nein“ löscht offene Vormerkungen; laufende Ausleihen bleiben unberührt.'),
        field('Reservierbar (im Kalender)', bookSel, 'Lehrkräfte können das Medium stundenweise im Kalender reservieren. „nein“ storniert zukünftige Reservierungen.')),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Setzen', kind: 'primary',
        onClick: async (x) => {
          const body = { invNos };
          if (loanSel.value) body.loanable = loanSel.value === 'yes';
          if (bookSel.value) body.bookable = bookSel.value === 'yes';
          if (body.loanable === undefined && body.bookable === undefined) { toast('Bitte mindestens eine Freigabe ändern.', true); return; }
          const r = await api('POST', '/api/items/flags', body);
          const extra = [r.cancelledReservations ? `${r.cancelledReservations} Vormerkungen gelöscht` : null, r.cancelledBookings ? `${r.cancelledBookings} Reservierungen storniert` : null, r.skipped ? `${r.skipped} Medien anderer Schulen übersprungen` : null].filter(Boolean);
          toast(`Freigaben bei ${r.updated} Medien gesetzt.` + (extra.length ? ' ' + extra.join(', ') + '.' : ''));
          x.close(); onDone();
        },
      }],
    });
  }

  // Neue Gruppe anlegen (optional gleich mit Medien)
  // Hinweis unter „Im Stöbern ohne Anmeldung zeigen“ (ab 16.5): wirkt nur, wenn die Schule ein Netz hat und die Funktion eingeschaltet ist
  const guestGroupHint = (g) => h('div', { class: 'hint' }, 'Bücher, Zeitschriften und CDs dieser Gruppe sind im Netz der Schule auch ohne Anmeldung zu sehen (nur ansehen, ohne Ausleihen und Namen).',
    g && g.tenantGuestNets === false ? ' Für die Schule ist noch kein Netz eingetragen.' : g && g.tenantGuestBrowse === false ? ' Zurzeit ist die Funktion in der Schule ausgeschaltet (Meine Schule → Stöbern ohne Anmeldung).' : '');
  function groupCreateDialog(invNos, onSaved) {
    const bookIn = h('input', { type: 'checkbox', checked: true });
    const guestIn = h('input', { type: 'checkbox' });
    const visIn = h('input', { type: 'checkbox', checked: true });
    const nameIn = h('input', { type: 'text', maxlength: '120', placeholder: 'z. B. Tablet-Koffer A' });
    const descIn = h('textarea', { maxlength: '500', placeholder: 'optional, z. B. 16 iPads mit Ladeschrank, Raum 204' });
    modal({
      title: 'Neue Gruppe',
      body: h('div', { class: 'form-grid' },
        field('Name', nameIn, null, 'full'), field('Beschreibung', descIn, null, 'full'),
        h('div', { class: 'field full' }, h('label', { class: 'check' }, bookIn, 'Im Kalender als Ganzes reservierbar'), h('div', { class: 'hint' }, 'Lehrkräfte können die ganze Gruppe (z. B. den Tablet-Koffer) für eine Zeit reservieren.')),
        h('div', { class: 'field full' }, h('label', { class: 'check' }, visIn, 'Sichtbar'), h('div', { class: 'hint' }, 'Ohne Haken ist die Gruppe eine reine Funktionsgruppe: ihre Medien erscheinen nicht im Stöbern und die Gruppe wird im Bestand nicht angezeigt.')),
        h('div', { class: 'field full' }, h('label', { class: 'check' }, guestIn, 'Im Stöbern ohne Anmeldung zeigen'), guestGroupHint(null)),
        invNos.length ? h('p', { class: 'muted full' }, `${invNos.length} ausgewählte Medien werden der Gruppe gleich hinzugefügt.`) : null),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Anlegen', kind: 'primary',
        onClick: async (x) => {
          const r = await api('POST', '/api/groups', { name: nameIn.value, description: descIn.value, invNos, bookable: bookIn.checked, visible: visIn.checked, guestBrowse: guestIn.checked });
          toast(`Gruppe ${r.code} angelegt` + (r.added ? ` (${r.added} Medien)` : '') + '.');
          x.close(); if (onSaved) onSaved(r);
        },
      }],
    });
    nameIn.focus();
  }

  // Gewählte Medien einer bestehenden oder neuen Gruppe zuordnen (aus dem Bestand)
  async function bulkGroupDialog(invNos, onDone) {
    const groups = await loadGroups('');
    const sel = select([['', '— Gruppe wählen —'], ...groups.map((g) => [String(g.id), `${g.name} (${g.code})` + (isAdmin() ? ' – ' + g.tenantName : '')]), ['new', '+ Neue Gruppe anlegen …']], '', () => { nameField.hidden = sel.value !== 'new'; });
    const nameIn = h('input', { type: 'text', maxlength: '120', placeholder: 'z. B. Tablet-Koffer A' });
    const nameField = field('Name der neuen Gruppe', nameIn);
    nameField.hidden = true;
    modal({
      title: `${invNos.length} Medien einer Gruppe zuordnen`,
      body: h('div', { class: 'form-grid' }, field('Gruppe', sel, 'Ein Medium gehört zu höchstens einer Gruppe.', 'full'), h('div', { class: 'full' }, nameField)),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Zuordnen', kind: 'primary',
        onClick: async (x) => {
          if (!sel.value) throw new Error('Bitte eine Gruppe wählen.');
          if (sel.value === 'new') {
            const r = await api('POST', '/api/groups', { name: nameIn.value, invNos });
            toast(`Gruppe ${r.code} angelegt (${r.added} Medien).`);
          } else {
            let r;
            try { r = await api('POST', `/api/groups/${sel.value}/members`, { invNos }); } catch (e) {
              if (e.code !== 'ingroup') throw e;
              if (!(await confirmBox('Medien sind schon in einer Gruppe', e.message + ' Jetzt umhängen?', 'Umhängen'))) return;
              r = await api('POST', `/api/groups/${sel.value}/members`, { invNos, move: true });
            }
            toast(`${r.added} Medien zur Gruppe hinzugefügt` + (r.moved ? ` (davon ${r.moved} umgehängt)` : '') + '.');
          }
          x.close(); onDone();
        },
      }],
    });
  }

  async function viewInventory(box, params) {
    const pick = (k, allowedVals) => { const v = params.get(k) || ''; return allowedVals.includes(v) ? v : ''; };
    const st = { q: '', type: pick('type', Object.keys(TYPES)), status: pick('status', ['active', 'defect', 'lost', 'retired']), availability: pick('availability', ['available', 'loaned', 'overdue']), damaged: pick('damaged', ['yes', 'no']), loan: pick('loan', ['yes', 'no']), book: pick('book', ['yes', 'no']), category: params.get('category') || '', group: params.get('group') || '', page: 1, seq: 0, sel: new Map() };
    const results = h('div');
    const qIn = h('input', { type: 'search', class: 'grow', placeholder: 'Suchen …', 'aria-label': 'Suche', autocomplete: 'off', oninput: debounce(() => { st.q = qIn.value; st.page = 1; load(); }, 250) });
    const typeSel = select(typeOptions('Alle Grundarten'), st.type, (v) => { st.type = v; st.page = 1; load(); }, { 'aria-label': 'Grundart' });
    const statusSel = select([['', 'Alle (ohne ausgesondert)'], ['active', 'aktiv'], ['defect', 'defekt'], ['lost', 'verloren'], ['retired', 'ausgesondert']], st.status, (v) => { st.status = v; st.page = 1; load(); }, { 'aria-label': 'Status' });
    const availSel = select([['', 'Jede Verfügbarkeit'], ['available', 'verfügbar'], ['loaned', 'ausgeliehen'], ['overdue', 'überfällig']], st.availability, (v) => { st.availability = v; st.page = 1; load(); }, { 'aria-label': 'Verfügbarkeit' });
    const damSel = select([['', 'Mit und ohne Schaden'], ['yes', 'Nur mit Schaden'], ['no', 'Nur ohne Schaden']], st.damaged, (v) => { st.damaged = v; st.page = 1; load(); }, { 'aria-label': 'Schäden' });
    const loanSel = select([['', 'Ausleihbar: alle'], ['yes', 'Nur ausleihbare'], ['no', 'Nur nicht ausleihbare']], st.loan, (v) => { st.loan = v; st.page = 1; load(); }, { 'aria-label': 'Ausleihbar' });
    const bookSel = select([['', 'Reservierbar: alle'], ['yes', 'Nur reservierbare'], ['no', 'Nur nicht reservierbare']], st.book, (v) => { st.book = v; st.page = 1; load(); }, { 'aria-label': 'Reservierbar' });
    const catSel = select([['', 'Alle Kategorien']], '', (v) => { st.category = v; st.page = 1; load(); }, { 'aria-label': 'Kategorie' });
    const groupSel = select([['', 'Alle Gruppen'], ['none', 'Ohne Gruppe']], '', (v) => { st.group = v; st.page = 1; load(); }, { 'aria-label': 'Gruppe' });
    // Auswahllisten für die Filter nachladen (der Bestand selbst erscheint sofort)
    Promise.all([loadCategories('').catch(() => []), loadGroups('').catch(() => [])]).then(([cats, groups]) => {
      const names = uniqueNames(cats, '');
      if (st.category && !names.some((n) => n.toLowerCase() === st.category.toLowerCase())) names.push(st.category);
      names.sort((a, b) => a.localeCompare(b, 'de')).forEach((n) => catSel.append(h('option', { value: n }, n)));
      catSel.value = st.category;
      groups.filter((g) => g.visible !== false).forEach((g) => groupSel.append(h('option', { value: String(g.id) }, g.name + (isAdmin() ? ' – ' + g.tenantName : ''))));
      groupSel.value = st.group;
    });
    const needSel = (fn) => () => { const items = [...st.sel.values()]; if (!items.length) { toast('Bitte zuerst Medien auswählen.', true); return; } fn(items); };
    const labelBtn = h('button', { class: 'btn', type: 'button', onclick: needSel((items) => printLabels(items)) }, 'Etiketten drucken');
    const catBtn = h('button', { class: 'btn', type: 'button', onclick: needSel((items) => bulkCategoryDialog(items.map((i) => i.invNo), () => { st.sel.clear(); updSel(); load(); }).catch((e) => toast(e.message, true))) }, 'Kategorie setzen …');
    const grpBtn = h('button', { class: 'btn', type: 'button', onclick: needSel((items) => bulkGroupDialog(items.map((i) => i.invNo), () => { st.sel.clear(); updSel(); load(); }).catch((e) => toast(e.message, true))) }, 'Zu Gruppe …');
    const flagsBtn = h('button', { class: 'btn', type: 'button', title: 'Ausleihbar und Reservierbar für die ausgewählten Medien gemeinsam setzen.', onclick: needSel((items) => bulkFlagsDialog(items.map((i) => i.invNo), () => { st.sel.clear(); updSel(); load(); })) }, 'Freigaben …');
    const delBtn = h('button', { class: 'btn danger', type: 'button', title: 'Die ausgewählten Medien endgültig löschen (Medien mit Ausleihhistorie bleiben erhalten).', onclick: needSel((items) => deleteItemsDialog(items, (gone) => { gone.forEach((i) => st.sel.delete(i)); updSel(); load(); }).catch((e) => toast(e.message, true))) }, 'Auswahl löschen …');
    const coverJobBtn = h('button', { class: 'btn', type: 'button', title: 'Sucht für Bücher, Zeitschriften und CDs ohne Titelbild automatisch ein Cover (anhand von ISBN/EAN).', onclick: () => runCoverJob() }, 'Cover nachladen');
    async function runCoverJob() {
      coverJobBtn.disabled = true;
      try {
        await api('POST', '/api/covers/job', {});
        toast('Cover-Suche gestartet. Das kann einige Minuten dauern.');
        for (let i = 0; i < 900; i++) {
          await sleep(2000);
          const s = await api('GET', '/api/covers/job');
          coverJobBtn.textContent = s.running ? `Cover-Suche läuft … ${s.done || 0}/${s.total || 0}` : 'Cover nachladen';
          if (!s.running) { toast(s.message || `Cover-Suche beendet: ${s.found || 0} gefunden.`, !s.ok); load(); break; }
        }
      } catch (e) { toast(e.message, true); } finally { coverJobBtn.disabled = false; coverJobBtn.textContent = 'Cover nachladen'; }
    }
    const updSel = () => {
      const n = st.sel.size;
      labelBtn.textContent = n ? `Etiketten drucken (${n})` : 'Etiketten drucken';
      catBtn.textContent = n ? `Kategorie setzen (${n}) …` : 'Kategorie setzen …';
      grpBtn.textContent = n ? `Zu Gruppe (${n}) …` : 'Zu Gruppe …';
      flagsBtn.textContent = n ? `Freigaben (${n}) …` : 'Freigaben …';
      delBtn.textContent = n ? `Auswahl löschen (${n}) …` : 'Auswahl löschen …';
    };
    box.append(h('h1', null, 'Bestand'),
      h('div', { class: 'toolbar' }, qIn, typeSel, statusSel, availSel),
      h('div', { class: 'toolbar' }, catSel, groupSel, loanSel, bookSel, damSel),
      h('div', { class: 'toolbar' },
        can('items.edit') ? h('button', { class: 'btn primary', type: 'button', onclick: () => itemDialog(null, load) }, '+ Neues Medium') : null,
        can('items.edit') ? h('button', { class: 'btn', type: 'button', onclick: () => importDialog(load) }, 'CSV-Import') : null,
        h('a', { class: 'btn', href: '/api/items/export', download: '' }, 'CSV-Export'), labelBtn, can('items.edit') ? catBtn : null, can('items.edit') ? flagsBtn : null, can('groups.manage') ? grpBtn : null, can('items.edit') ? delBtn : null,
        state.me.settings.coversEnabled && can('items.edit') ? coverJobBtn : null));
    box.append(results);

    async function load() {
      const my = ++st.seq;
      try {
        const d = await api('GET', '/api/items?' + qs({ q: st.q, type: st.type, status: st.status, availability: st.availability, category: st.category, damaged: st.damaged, loan: st.loan, book: st.book, group: st.group && st.group !== 'none' ? st.group : '', grouped: st.group === 'none' ? 'no' : '', page: st.page }));
        if (my !== st.seq) return;
        clear(results);
        if (!d.items.length) { results.append(h('div', { class: 'card' }, emptyBox('Keine Medien gefunden.'))); return; }
        const all = h('input', { type: 'checkbox', 'aria-label': 'Alle auswählen', onchange: (e) => { d.items.forEach((it) => { if (e.target.checked) st.sel.set(it.invNo, it); else st.sel.delete(it.invNo); }); updSel(); results.querySelectorAll('tbody input[type=checkbox]').forEach((c) => (c.checked = e.target.checked)); } });
        results.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, all), h('th', null, 'Inventarnr.'), h('th', null, 'Titel'), h('th', null, 'Grundart'), isAdmin() ? h('th', null, 'Schule') : null, h('th', null, 'Kategorie / Gruppe'), h('th', null, 'Standort'), h('th', null, 'Status'), h('th', null, ''))),
          h('tbody', null, d.items.map((it) => h('tr', null,
            h('td', null, h('input', { type: 'checkbox', checked: st.sel.has(it.invNo), 'aria-label': 'Auswählen', onchange: (e) => { if (e.target.checked) st.sel.set(it.invNo, it); else st.sel.delete(it.invNo); updSel(); } })),
            h('td', null, h('span', { class: 'mono' }, it.invNo), it.acquiredYear ? h('span', { class: 'sub' }, 'angeschafft ' + it.acquiredYear) : null),
            h('td', null, h('div', { class: 'media' }, coverImg(it.coverId, it.itemType, 'thumb'), h('div', null, h('strong', null, it.title), h('span', { class: 'sub' }, joinNice([it.creator, it.isbn || it.issn || it.ean || it.serialNo])), it.metaPending ? badge('Änderung wartet', 'warn') : null))),
            h('td', null, typeBadge(it.itemType), it.loanable ? [' ', badge('ausleihbar', 'ok')] : null, it.bookable ? [' ', badge('reservierbar', 'ok')] : null),
            isAdmin() ? h('td', null, it.tenantName) : null,
            h('td', null, it.category || '', it.groupName && it.groupVisible !== false ? h('span', { class: 'sub' }, h('a', { href: '#/gruppen?' + qs({ open: it.groupCode }) }, it.groupName)) : null),
            h('td', null, it.location || ''),
            h('td', null, statusBadge(it), it.loaned ? h('span', { class: 'sub' }, it.borrower) : null,
              it.damageCount > 0 ? h('span', { class: 'sub dmg-note', title: it.damageLabels || '' }, '⚠ ' + (it.damageLabels || `${it.damageCount} Schaden`)) : null),
            h('td', { class: 'actions' },
              can('items.edit') ? [h('button', { class: 'btn small', type: 'button', onclick: () => itemDialog(it, load) }, 'Bearbeiten'), ' ',
                h('button', { class: 'btn small', type: 'button', onclick: () => damageDialog(it.invNo, it.title, load) }, it.damageCount > 0 ? 'Schäden' : 'Schaden …'), ' ',
                h('button', { class: 'btn small danger', type: 'button', onclick: () => deleteItemsDialog([it], (gone) => { gone.forEach((i) => st.sel.delete(i)); updSel(); load(); }).catch((e) => toast(e.message, true)) }, 'Löschen'), ' '] : null,
              can('loans.manage') ? h('button', { class: 'btn small', type: 'button', onclick: () => showHistory(it.invNo).catch((e) => toast(e.message, true)) }, 'Verlauf') : null)))))),
        pager(results, d.total, d.page, d.pageSize, (p) => { st.page = p; load(); }));
      } catch (e) { clear(results); results.append(errorBox(e)); }
    }
    load();
  }

  // Sammel-Ausleihe (z. B. ein ganzer Tablet-Koffer): Medien gemeinsam zurücknehmen oder verlängern
  async function batchDialog(batchId, onChanged) {
    const d = await api('GET', '/api/loans/batch/' + encodeURIComponent(batchId));
    const open = d.loans.filter((l) => !l.returnDate);
    const sel = new Set(open.map((l) => l.id));
    const defects = new Set();
    const count = h('span', { class: 'muted' });
    const upd = () => { count.textContent = open.length ? `${sel.size} von ${open.length} offenen Medien ausgewählt` : 'Alle Medien sind zurückgegeben.'; };
    const all = h('input', { type: 'checkbox', checked: true, 'aria-label': 'Alle offenen auswählen', onchange: (e) => { open.forEach((l) => { if (e.target.checked) sel.add(l.id); else sel.delete(l.id); }); body.querySelectorAll('tbody input.pickrow').forEach((c) => (c.checked = e.target.checked)); upd(); } });
    const body = h('div', null,
      h('p', { class: 'muted' }, joinNice([`Entleiher: ${d.borrower}`, d.groupName ? `Gruppe: ${d.groupName}` : null])),
      h('div', { class: 'toolbar' }, count),
      h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, open.length ? all : ''), h('th', null, 'Medium'), h('th', null, 'Fällig / Zurück'), h('th', null, 'Defekt?'))),
        h('tbody', null, d.loans.map((l) => {
          const isOpen = !l.returnDate;
          return h('tr', null,
            h('td', null, isOpen ? h('input', { type: 'checkbox', class: 'pickrow', checked: true, 'aria-label': 'Auswählen', onchange: (e) => { if (e.target.checked) sel.add(l.id); else sel.delete(l.id); upd(); } }) : ''),
            h('td', null, h('strong', null, l.title), h('span', { class: 'sub mono' }, joinNice([l.invNo, l.serialNo]))),
            h('td', null, isOpen ? (l.overdue ? badge('überfällig: ' + fmtDate(l.dueDate), 'bad') : badge(fmtDate(l.dueDate), 'ok')) : badge('zurück ' + fmtDateTime(l.returnDate))),
            h('td', null, isOpen ? h('input', { type: 'checkbox', 'aria-label': 'Beim Zurücknehmen als defekt markieren', onchange: (e) => { if (e.target.checked) defects.add(l.invNo); else defects.delete(l.invNo); } }) : ''));
        })))));
    upd();
    const reopen = (remaining) => { onChanged(); if (remaining > 0) batchDialog(batchId, onChanged).catch((e) => toast(e.message, true)); };
    const chosen = () => { if (!sel.size) throw new Error('Bitte mindestens ein Medium auswählen.'); return open.filter((l) => sel.has(l.id)); };
    const actions = [{ label: 'Schließen', onClick: (x) => { x.close(); onChanged(); } }];
    if (open.length) {
      actions.push({
        label: 'Verlängern', onClick: async (x) => {
          const r = await api('POST', '/api/loans/renew-many', { loanIds: chosen().map((l) => l.id) });
          toast(`${r.renewed} Medien verlängert bis ${fmtDate(r.dueDate)}.` + (r.skipped ? ` ${r.skipped} waren nicht mehr offen.` : ''));
          x.close(); reopen(open.length);
        },
      }, {
        label: 'Ausgewählte zurücknehmen', kind: 'primary', onClick: async (x) => {
          const pick = chosen();
          const invs = pick.map((l) => l.invNo);
          const r = await api('POST', '/api/loans/return-many', { invNos: invs, defects: invs.filter((i) => defects.has(i)) });
          toast(`${r.returned} Medien zurückgenommen` + (r.defect ? `, ${r.defect} als defekt markiert` : '') + '.');
          (r.reservations || []).forEach((n) => toast(`Bitte bereitlegen: ${n.title} (${n.invNo}) ist für ${n.name} vorgemerkt.`));
          x.close(); reopen(open.length - r.returned);
        },
      });
    }
    modal({ title: d.groupName ? `Sammel-Ausleihe „${d.groupName}“` : 'Sammel-Ausleihe', body, wide: true, actions, onClose: () => { } });
  }

  // ------------------------------------------------------------------ Ausleihen (Liste)
  async function viewLoans(box, params) {
    const wanted = params ? params.get('state') : '';
    const st = { state: ['open', 'overdue', 'returned'].includes(wanted) ? wanted : 'open', q: '', page: 1, seq: 0 };
    const results = h('div');
    const tabs = h('div', { class: 'tabs', role: 'tablist' });
    const qIn = h('input', { type: 'search', placeholder: 'Medium, Person oder Gruppe suchen …', 'aria-label': 'Suche', autocomplete: 'off', oninput: debounce(() => { st.q = qIn.value; st.page = 1; load(); }, 250) });
    function drawTabs() {
      clear(tabs);
      [['open', 'Offen'], ['overdue', 'Überfällig'], ['returned', 'Zurückgegeben']].forEach(([id, label]) => tabs.append(h('button', { type: 'button', role: 'tab', 'aria-selected': st.state === id ? 'true' : 'false', onclick: () => { st.state = id; st.page = 1; drawTabs(); load(); } }, label)));
    }
    box.append(h('h1', null, 'Ausleihen'), tabs, h('div', { class: 'toolbar' }, qIn), results);
    drawTabs();
    async function load() {
      const my = ++st.seq;
      try {
        const d = await api('GET', '/api/loans?' + qs({ state: st.state, q: st.q, page: st.page }));
        if (my !== st.seq) return;
        clear(results);
        if (!d.items.length) { results.append(h('div', { class: 'card' }, emptyBox('Keine Einträge.'))); return; }
        const dueCell = (l) => (st.state === 'returned' ? fmtDateTime(l.returnDate) : (l.overdue ? badge('überfällig: ' + fmtDate(l.dueDate), 'bad') : badge(fmtDate(l.dueDate), 'ok')));
        const row = (l) => {
          // Mehrere Medien einer Sammel-Ausleihe stehen in EINER Zeile
          if (l.batchId && Number(l.batchSize) > 1) {
            return h('tr', null,
              h('td', null, h('strong', null, l.groupName || 'Sammel-Ausleihe'), h('span', { class: 'sub' }, `${l.batchSize} Medien`)),
              h('td', null, l.borrower, isAdmin() ? h('span', { class: 'sub' }, l.tenantName) : null),
              h('td', null, fmtDateTime(l.loanDate), h('span', { class: 'sub' }, 'von ' + l.lentBy)),
              h('td', null, dueCell(l)),
              h('td', { class: 'actions' }, h('button', { class: 'btn small primary', type: 'button', onclick: () => batchDialog(l.batchId, load).catch((e) => toast(e.message, true)) }, st.state === 'returned' ? 'Anzeigen' : 'Öffnen')));
          }
          return h('tr', null,
            h('td', null, h('strong', null, l.title), h('span', { class: 'sub mono' }, l.invNo), l.groupName ? h('span', { class: 'sub' }, 'Gruppe: ' + l.groupName) : null),
            h('td', null, l.borrower, isAdmin() ? h('span', { class: 'sub' }, l.tenantName) : null),
            h('td', null, fmtDateTime(l.loanDate), h('span', { class: 'sub' }, 'von ' + l.lentBy)),
            h('td', null, dueCell(l)),
            h('td', { class: 'actions' }, st.state === 'returned' ? null : [
              h('button', { class: 'btn small', type: 'button', onclick: async () => { try { const r = await api('POST', '/api/loans/return', { invNo: l.invNo }); toast(`Zurückgenommen: ${r.title}` + (r.nextReservation ? ` – bitte für ${r.nextReservation} bereitlegen` : '')); load(); } catch (e) { toast(e.message, true); } } }, 'Zurücknehmen'), ' ',
              h('button', { class: 'btn small', type: 'button', onclick: async () => { try { const r = await api('POST', `/api/loans/${l.id}/renew`, {}); toast('Verlängert bis ' + fmtDate(r.dueDate)); load(); } catch (e) { toast(e.message, true); } } }, 'Verlängern')]));
        };
        results.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Medium'), h('th', null, 'Entleiher'), h('th', null, 'Ausgeliehen'), h('th', null, st.state === 'returned' ? 'Zurückgegeben' : 'Fällig'), h('th', null, ''))),
          h('tbody', null, d.items.map(row)))),
        pager(results, d.total, d.page, d.pageSize, (p) => { st.page = p; load(); }));
      } catch (e) { clear(results); results.append(errorBox(e)); }
    }
    load();
  }

  // ------------------------------------------------------------------ Vormerkungen (Lehrkräfte)
  async function viewReservations(box) {
    const d = await api('GET', '/api/reservations');
    box.append(h('h1', null, 'Vormerkungen'));
    if (!d.items.length) { box.append(h('div', { class: 'card' }, emptyBox('Keine offenen Vormerkungen.'))); return; }
    const reload = () => { clear(box); viewReservations(box); };
    box.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
      h('thead', null, h('tr', null, h('th', null, 'Medium'), h('th', null, 'Vorgemerkt von'), h('th', null, 'Seit'), h('th', null, 'Status'), h('th', null, ''))),
      h('tbody', null, d.items.map((r) => h('tr', null,
        h('td', null, h('strong', null, r.title), h('span', { class: 'sub mono' }, r.invNo)),
        h('td', null, r.userName, h('span', { class: 'sub' }, r.userSam)),
        h('td', null, fmtDateTime(r.createdAt)),
        h('td', null, r.loaned ? badge('zurück am ' + fmtDate(r.dueDate), 'warn') : badge('verfügbar', 'ok')),
        h('td', { class: 'actions' },
          r.loaned ? null : h('a', { class: 'btn small primary', href: '#/ausleihe?' + qs({ inv: r.invNo, sam: r.userSam, name: r.userName }) }, 'Ausleihen'), ' ',
          h('button', { class: 'btn small', type: 'button', onclick: async () => { try { await api('DELETE', '/api/reservations/' + r.id, {}); toast('Vormerkung gelöscht.'); reload(); } catch (e) { toast(e.message, true); } } }, 'Stornieren'))))))),
    pager(box, d.total, d.page, d.pageSize, () => { }));
  }

  // ------------------------------------------------------------------ Inventarnummer-Suche (global)
  async function viewLookup(box) {
    const out = h('div');
    const inp = h('input', { type: 'text', class: 'scan', placeholder: 'Inventarnummer eingeben (gilt für alle Schulen) …', autocomplete: 'off', autocapitalize: 'characters', 'aria-label': 'Inventarnummer' });
    box.append(h('h1', null, 'Inventarnummer-Suche'), h('p', { class: 'muted' }, 'Inventarnummern sind schulübergreifend eindeutig. Hier sehen Sie, zu welcher Schule ein Medium gehört.'), inp, out);
    inp.addEventListener('keydown', async (e) => {
      if (e.key !== 'Enter') return;
      const inv = inp.value.trim().toUpperCase();
      if (!inv) return;
      clear(out);
      try {
        const it = await api('GET', '/api/lookup/' + encodeURIComponent(inv));
        const card = h('div', { class: 'card itemcard' },
          h('div', { class: 'head' }, h('div', { class: 'media' }, it.own ? coverImg(it.coverId, it.itemType, 'thumb') : null, h('div', null, h('h2', null, it.title), h('span', { class: 'muted' }, [TYPES[it.itemType], it.creator].filter(Boolean).join(' · ')))), statusBadge(it)),
          h('dl', { class: 'kv' }, h('dt', null, 'Inventarnummer'), h('dd', { class: 'mono' }, it.invNo), h('dt', null, 'Gehört zu'), h('dd', null, it.tenantName), it.own && it.location ? [h('dt', null, 'Standort'), h('dd', null, it.location)] : null,
            it.own && it.loaned ? [it.canLoans ? [h('dt', null, 'Ausgeliehen an'), h('dd', null, it.borrower)] : null, h('dt', null, 'Fällig am'), h('dd', null, fmtDate(it.dueDate))] : null));
        if (it.own) {
          const bar = h('div', { class: 'toolbar' },
            can('loans.manage') ? h('a', { class: 'btn', href: '#/ausleihe?' + qs({ inv: it.invNo }) }, 'Zur Ausleihe / Rückgabe') : null,
            can('loans.manage') ? h('button', { class: 'btn', type: 'button', onclick: () => showHistory(it.invNo).catch((x) => toast(x.message, true)) }, 'Ausleihhistorie') : null);
          if (isAdmin() && !it.loaned) {
            const target = select(state.me.tenants.filter((t) => t.id !== it.tenantId).map((t) => [t.id, t.name]), '', null, { 'aria-label': 'Ziel-Schule' });
            bar.append(target, h('button', { class: 'btn danger', type: 'button', onclick: async () => {
              if (!target.value) return;
              if (!(await confirmBox('Medium umsetzen', `„${it.title}“ (${it.invNo}) an die ausgewählte Schule umsetzen? Die Inventarnummer bleibt erhalten, Vormerkungen werden gelöscht.`, 'Umsetzen', true))) return;
              try { await api('POST', `/api/items/${encodeURIComponent(it.invNo)}/transfer`, { tenantId: target.value }); toast('Medium umgesetzt.'); inp.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); } catch (x) { toast(x.message, true); }
            } }, 'An andere Schule umsetzen'));
          }
          card.append(bar);
        } else card.append(h('p', { class: 'muted' }, 'Dieses Medium gehört nicht zu Ihrer Schule; Details sind nur dem Schulträger zugänglich.'));
        out.append(card);
      } catch (x) { out.append(h('div', { class: 'card form-error' }, x.message)); }
    });
    inp.focus();
  }

  // ------------------------------------------------------------------ Gruppen & Sets
  // Medien zu einer bestehenden Gruppe hinzufügen (Suche im Bestand der Schule der Gruppe)
  function addMembersDialog(g, onDone) {
    const picked = new Map();
    const st = { q: '', type: '', scope: 'no', seq: 0 };
    const list = h('div', { class: 'picklist', role: 'group', 'aria-label': 'Medien' });
    const count = h('span', { class: 'muted' });
    const note = h('p', { class: 'muted' });
    const upd = () => { count.textContent = picked.size ? `${picked.size} ausgewählt` : 'Nichts ausgewählt'; };
    let shown = [];
    const qIn = h('input', { type: 'search', placeholder: 'Medium suchen (Titel, Inventarnummer, Seriennummer) …', 'aria-label': 'Medium suchen', autocomplete: 'off', oninput: debounce(() => { st.q = qIn.value; load(); }, 250) });
    const typeSel = select(typeOptions('Alle Grundarten'), '', (v) => { st.type = v; load(); }, { 'aria-label': 'Grundart' });
    const scopeSel = select([['no', 'Nur Medien ohne Gruppe'], ['all', 'Alle Medien (andere Gruppe: umhängen)']], 'no', (v) => { st.scope = v; load(); }, { 'aria-label': 'Auswahl' });
    async function load() {
      const my = ++st.seq;
      try {
        const d = await api('GET', '/api/items?' + qs({ q: st.q, type: st.type, grouped: st.scope === 'no' ? 'no' : '', tenant: g.tenantId, pageSize: 100 }));
        if (my !== st.seq) return;
        shown = d.items.filter((it) => it.groupId !== g.id);
        clear(list);
        if (!shown.length) list.append(emptyBox('Keine passenden Medien gefunden.'));
        shown.forEach((it) => {
          const id = 'am' + (++state.seq);
          list.append(h('div', { class: 'pick' },
            h('input', { id, type: 'checkbox', checked: picked.has(it.invNo), onchange: (e) => { if (e.target.checked) picked.set(it.invNo, it); else picked.delete(it.invNo); upd(); } }),
            h('label', { class: 'pick-main', for: id }, h('strong', null, it.title), h('small', { class: 'sub' }, joinNice([it.invNo, it.serialNo, it.category]))),
            it.groupName ? badge('Gruppe: ' + it.groupName, 'warn') : null));
        });
        note.textContent = d.total > shown.length ? `Es werden die ersten ${d.items.length} von ${d.total} Treffern angezeigt – bitte die Suche eingrenzen.` : '';
      } catch (e) { clear(list); list.append(errorBox(e)); }
    }
    load(); upd();
    modal({
      title: `Medien zu „${g.name}“ hinzufügen`, wide: true,
      body: h('div', null,
        h('div', { class: 'toolbar' }, qIn, typeSel, scopeSel),
        h('div', { class: 'toolbar' },
          h('button', { class: 'btn small', type: 'button', onclick: () => { shown.forEach((it) => picked.set(it.invNo, it)); load(); upd(); } }, 'Alle angezeigten auswählen'),
          h('button', { class: 'btn small', type: 'button', onclick: () => { picked.clear(); load(); upd(); } }, 'Auswahl leeren'), count),
        list, note),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Hinzufügen', kind: 'primary',
        onClick: async (x) => {
          if (!picked.size) throw new Error('Bitte mindestens ein Medium auswählen.');
          const invNos = [...picked.keys()];
          let r;
          try { r = await api('POST', `/api/groups/${g.id}/members`, { invNos }); } catch (e) {
            if (e.code !== 'ingroup') throw e;
            if (!(await confirmBox('Medien sind schon in einer Gruppe', e.message + ' Jetzt umhängen?', 'Umhängen'))) return;
            r = await api('POST', `/api/groups/${g.id}/members`, { invNos, move: true });
          }
          toast(`${r.added} Medien hinzugefügt` + (r.moved ? ` (davon ${r.moved} umgehängt)` : '') + '.');
          x.close(); onDone();
        },
      }],
    });
    qIn.focus();
  }

  async function groupDialog(key, onChanged) {
    const g = await api('GET', '/api/groups/' + encodeURIComponent(key));
    const canEdit = can('groups.manage');
    const nameIn = h('input', { type: 'text', maxlength: '120', value: g.name, readOnly: !canEdit });
    const descIn = h('textarea', { maxlength: '500', value: g.description || '', readOnly: !canEdit });
    const bookIn = h('input', { type: 'checkbox', checked: g.bookable !== false, disabled: !canEdit });
    const guestIn = h('input', { type: 'checkbox', checked: !!g.guestBrowse, disabled: !canEdit });
    const visIn = h('input', { type: 'checkbox', checked: g.visible !== false, disabled: !canEdit });
    const reserveAction = g.bookable !== false && can('bookings.create') ? [{ label: 'Im Kalender reservieren', onClick: (x) => { x.close(); location.hash = '#/kalender?' + qs({ set: g.id }); } }] : [];
    const sel = new Set();
    const count = h('span', { class: 'muted' });
    const upd = () => { count.textContent = `${g.members.length} Medien` + (sel.size ? `, ${sel.size} ausgewählt` : ''); };
    const rows = g.members.map((m) => {
      const id = 'gm' + (++state.seq);
      return h('div', { class: 'pick' },
        h('input', { id, type: 'checkbox', 'aria-label': m.title, onchange: (e) => { if (e.target.checked) sel.add(m.invNo); else sel.delete(m.invNo); upd(); } }),
        h('label', { class: 'pick-main', for: id }, h('strong', null, m.title), h('small', { class: 'sub' }, joinNice([m.invNo, m.serialNo, m.category, m.location]))),
        m.status !== 'active' ? badge(STATUS[m.status] || m.status, 'bad') : (m.loaned ? (m.overdue ? badge(`überfällig (${m.borrower})`, 'bad') : badge(`ausgeliehen: ${m.borrower}`, 'warn')) : (m.loanable === false ? badge('nicht ausleihbar') : badge('verfügbar', 'ok'))));
    });
    upd();
    const reopen = (x) => { x.close(); onChanged(); groupDialog(g.id, onChanged).catch((e) => toast(e.message, true)); };
    modal({
      title: `Gruppe ${g.code}${isAdmin() ? ' – ' + g.tenantName : ''}`, wide: true,
      body: h('div', { class: 'form-grid' },
        field('Name', nameIn), field('Etikett', h('input', { type: 'text', value: g.code, readOnly: true }), 'Wird zum Scannen der ganzen Gruppe an der Ausleihe verwendet.'),
        field('Beschreibung', descIn, null, 'full'),
        h('div', { class: 'field full' }, h('label', { class: 'check' }, bookIn, 'Im Kalender als Ganzes reservierbar'), h('div', { class: 'hint' }, 'Die Gruppe kann dann als Set reserviert werden. Ob einzelne Medien auch allein buchbar sind, ist davon unabhängig.')),
        h('div', { class: 'field full' }, h('label', { class: 'check' }, visIn, 'Sichtbar'), h('div', { class: 'hint' }, 'Ohne Haken ist die Gruppe eine reine Funktionsgruppe: ihre Medien erscheinen nicht im Stöbern und die Gruppe wird im Bestand nicht angezeigt.')),
        h('div', { class: 'field full' }, h('label', { class: 'check' }, guestIn, 'Im Stöbern ohne Anmeldung zeigen'), guestGroupHint(g)),
        h('div', { class: 'field full' }, h('label', null, 'Medien der Gruppe'), h('div', { class: 'toolbar' }, count), g.members.length ? h('div', { class: 'picklist', role: 'group', 'aria-label': 'Medien der Gruppe' }, rows) : emptyBox('Die Gruppe enthält noch keine Medien.'))),
      actions: [
        { label: 'Schließen', onClick: (x) => x.close() },
        ...reserveAction,
        ...(!canEdit ? [] : [
        {
          label: 'Gruppe löschen', kind: 'danger', onClick: async (x) => {
            if (!(await confirmBox('Gruppe löschen', `Gruppe „${g.name}“ löschen? Die ${g.members.length} Medien bleiben im Bestand, gehören danach aber zu keiner Gruppe mehr.`, 'Löschen', true))) return;
            await api('DELETE', '/api/groups/' + g.id, {});
            toast('Gruppe gelöscht.'); x.close(); onChanged();
          },
        },
        {
          label: 'Ausgewählte entfernen', onClick: async (x) => {
            if (!sel.size) throw new Error('Bitte zuerst Medien in der Liste auswählen.');
            const r = await api('POST', `/api/groups/${g.id}/members/remove`, { invNos: [...sel] });
            toast(`${r.removed} Medien aus der Gruppe entfernt.`); reopen(x);
          },
        },
        { label: 'Medien hinzufügen …', onClick: async (x) => { addMembersDialog(g, () => reopen(x)); } },
        {
          label: 'Speichern', kind: 'primary', onClick: async (x) => {
            await api('PUT', '/api/groups/' + g.id, { name: nameIn.value, description: descIn.value, bookable: bookIn.checked, visible: visIn.checked, guestBrowse: guestIn.checked });
            toast('Gespeichert.'); x.close(); onChanged();
          },
        }]),
      ],
    });
  }

  async function viewGroups(box, params) {
    const st = { q: '', seq: 0 };
    const results = h('div');
    const qIn = h('input', { type: 'search', class: 'grow', placeholder: 'Gruppe suchen …', 'aria-label': 'Suche', autocomplete: 'off', oninput: debounce(() => { st.q = qIn.value; load(); }, 250) });
    box.append(h('h1', null, 'Gruppen & Sets'),
      h('p', { class: 'muted' }, 'Mehrere Geräte oder Medien (z. B. ein Tablet-Koffer) zu einer Gruppe zusammenfassen. Eine Gruppe wird in einem Zug an eine Klasse oder Person ausgeliehen und zurückgenommen – die einzelnen Geräte müssen dabei nicht erfasst werden. Ein Medium gehört zu höchstens einer Gruppe.'),
      h('div', { class: 'toolbar' }, qIn, can('groups.manage') ? h('button', { class: 'btn primary', type: 'button', onclick: () => groupCreateDialog([], load) }, '+ Neue Gruppe') : null), results);

    async function load() {
      const my = ++st.seq;
      try {
        const d = await api('GET', '/api/groups?' + qs({ q: st.q }));
        if (my !== st.seq) return;
        clear(results);
        if (!d.groups.length) { results.append(h('div', { class: 'card' }, emptyBox(st.q ? 'Keine Gruppe gefunden.' : 'Es gibt noch keine Gruppen. Legen Sie eine Gruppe an oder wählen Sie im Bestand Medien aus und ordnen Sie sie einer Gruppe zu.'))); return; }
        results.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Etikett'), h('th', null, 'Gruppe'), isAdmin() ? h('th', null, 'Schule') : null, h('th', null, 'Medien'), h('th', null, 'Verfügbarkeit'), h('th', null, ''))),
          h('tbody', null, d.groups.map((g) => h('tr', null,
            h('td', { class: 'mono' }, g.code),
            h('td', null, h('strong', null, g.name), g.bookable ? [' ', badge('im Kalender', 'ok')] : null, g.visible === false ? [' ', h('span', { class: 'badge', title: 'Reine Funktionsgruppe: Medien erscheinen nicht im Stöbern, die Gruppe nicht im Bestand' }, '👁️ nicht sichtbar')] : null, g.guestBrowse ? [' ', h('span', { class: 'badge info', title: 'Im Stöbern ohne Anmeldung sichtbar (Netz der Schule)' }, '🌐 ohne Anmeldung')] : null, g.description ? h('span', { class: 'sub' }, g.description) : null),
            isAdmin() ? h('td', null, g.tenantName) : null,
            h('td', null, String(g.memberCount)),
            h('td', null, g.memberCount ? [badge(`${g.availableCount} verfügbar`, g.availableCount ? 'ok' : ''), ' ', g.loanedCount ? badge(`${g.loanedCount} ausgeliehen` + (g.overdueCount ? `, ${g.overdueCount} überfällig` : ''), g.overdueCount ? 'bad' : 'warn') : null, ' ', g.unavailableCount ? badge(`${g.unavailableCount} nicht ausleihbar`, 'bad') : null] : badge('leer')),
            h('td', { class: 'actions' },
              can('loans.manage') ? [h('a', { class: 'btn small primary', href: '#/ausleihe?' + qs({ group: g.code }) }, 'Ausleihe'), ' '] : null,
              g.bookable && can('bookings.create') ? [h('a', { class: 'btn small', href: '#/kalender?' + qs({ set: g.id }) }, 'Reservieren'), ' '] : null,
              h('button', { class: 'btn small', type: 'button', onclick: () => groupDialog(g.id, load).catch((e) => toast(e.message, true)) }, 'Öffnen'), ' ',
              h('button', { class: 'btn small', type: 'button', onclick: () => printLabels([{ invNo: g.code, title: g.name, tenantName: g.tenantName }]) }, 'Etikett'))))))));
      } catch (e) { clear(results); results.append(errorBox(e)); }
    }
    await load();
    const open = params.get('open');
    if (open) { history.replaceState(null, '', '#/gruppen'); groupDialog(open.toUpperCase(), load).catch((e) => toast(e.message, true)); }
  }

  // ------------------------------------------------------------------ Kategorien
  function categoryDialog(cat, onSaved) {
    const isNew = !cat;
    const c = cat || {};
    const nameIn = h('input', { type: 'text', maxlength: '80', value: c.name || '' });
    const typeSel = select([['', 'Alle Grundarten'], ...Object.entries(TYPES)], c.itemType || '', null, { 'aria-label': 'Grundart' });
    const daysIn = h('input', { type: 'number', min: '1', max: '365', value: c.loanDays || '', placeholder: 'Standard' });
    modal({
      title: isNew ? 'Neue Kategorie' : `Kategorie „${c.name}“`,
      body: h('div', { class: 'form-grid' },
        field('Name', nameIn, isNew ? null : (c.itemCount ? `Beim Umbenennen werden die ${c.itemCount} zugeordneten Medien mit umbenannt.` : null), 'full'),
        field('Gilt für', typeSel, 'Nur zur Auswahl-Hilfe: schränkt die Vorschläge im Medien-Dialog ein.'),
        field('Abweichende Leihfrist (Tage)', daysIn, 'Leer = Leihfrist der Grundart. Gilt für Ausleihe und Verlängerung der Medien dieser Kategorie.')),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Speichern', kind: 'primary',
        onClick: async (x) => {
          const body = { name: nameIn.value, itemType: typeSel.value, loanDays: daysIn.value };
          if (isNew) await api('POST', '/api/categories', body); else await api('PUT', '/api/categories/' + c.id, body);
          toast('Kategorie gespeichert.'); x.close(); onSaved();
        },
      }],
    });
    nameIn.focus();
  }

  async function viewCategories(box) {
    const results = h('div');
    const canCreate = !!writeTenant();
    box.append(h('h1', null, 'Kategorien'),
      h('p', { class: 'muted' }, 'Kategorien (Fächer, Rubriken) gliedern den Bestand und erscheinen beim Stöbern. Pro Kategorie kann eine eigene Leihfrist festgelegt werden. Neue Namen, die im Medien-Dialog oder beim Import verwendet werden, legen automatisch eine Kategorie an.'),
      h('div', { class: 'toolbar' }, can('categories.manage') ? h('button', { class: 'btn primary', type: 'button', disabled: !canCreate, title: canCreate ? null : 'Bitte oben zuerst eine Schule wählen.', onclick: () => categoryDialog(null, load) }, '+ Neue Kategorie') : null), results);
    async function load() {
      try {
        const d = await api('GET', '/api/categories');
        clear(results);
        if (!d.categories.length) { results.append(h('div', { class: 'card' }, emptyBox('Noch keine Kategorien.'))); return; }
        results.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Kategorie'), isAdmin() ? h('th', null, 'Schule') : null, h('th', null, 'Gilt für'), h('th', null, 'Leihfrist'), h('th', null, 'Medien'), h('th', null, ''))),
          h('tbody', null, d.categories.map((c) => h('tr', null,
            h('td', null, h('strong', null, c.name)),
            isAdmin() ? h('td', null, c.tenantName) : null,
            h('td', null, c.itemType ? (TYPES[c.itemType] || c.itemType) : 'alle Typen'),
            h('td', null, c.loanDays ? `${c.loanDays} Tage` : h('span', { class: 'muted' }, 'Standard')),
            h('td', null, String(c.itemCount)),
            h('td', { class: 'actions' },
              c.itemCount ? [h('a', { class: 'btn small', href: '#/bestand?' + qs({ category: c.name }) }, 'Medien anzeigen'), ' '] : null,
              !can('categories.manage') ? null : [h('button', { class: 'btn small', type: 'button', onclick: () => categoryDialog(c, load) }, 'Bearbeiten'), ' ',
              h('button', { class: 'btn small', type: 'button', disabled: c.itemCount > 0, title: c.itemCount > 0 ? 'Die Kategorie wird noch verwendet.' : null, onclick: async () => {
                if (!(await confirmBox('Kategorie löschen', `Kategorie „${c.name}“ löschen?`, 'Löschen', true))) return;
                try { await api('DELETE', '/api/categories/' + c.id, {}); toast('Kategorie gelöscht.'); load(); } catch (e) { toast(e.message, true); }
              } }, 'Löschen')])))))));
      } catch (e) { clear(results); results.append(errorBox(e)); }
    }
    await load();
  }

  // ------------------------------------------------------------------ Schadenarten (Schadenmatrix je Grundart)
  // Matrix: Zeilen = Schadenarten der Schule, Spalten = Grundarten. Änderungen wirken sofort; ein Schaden, der „unbrauchbar“ macht,
  // setzt das Exemplar auf „defekt“.
  async function viewDamageTypes(box) {
    if (isAdmin() && !writeTenant()) { needSchool(box, 'Schadenarten'); return; }
    const results = h('div');
    const labelIn = h('input', { type: 'text', maxlength: '80', placeholder: 'Neue Schadenart, z. B. Seiten lose', 'aria-label': 'Neue Schadenart', autocomplete: 'off' });
    const typeBoxes = Object.entries(TYPES).map(([k, v]) => ({ k, cb: h('input', { type: 'checkbox', checked: true }), v }));
    const blockIn = h('input', { type: 'checkbox' });
    const addBtn = h('button', { class: 'btn primary', type: 'button', onclick: () => addType() }, 'Hinzufügen');
    labelIn.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); addType(); } });
    async function addType() {
      const itemTypes = typeBoxes.filter((x) => x.cb.checked).map((x) => x.k);
      if (!labelIn.value.trim()) { toast('Bitte eine Bezeichnung eingeben.', true); labelIn.focus(); return; }
      if (!itemTypes.length) { toast('Bitte mindestens eine Grundart wählen.', true); return; }
      addBtn.disabled = true;
      try {
        await api('POST', '/api/damage-types', { label: labelIn.value, itemTypes, blocksUse: blockIn.checked });
        labelIn.value = ''; blockIn.checked = false; toast('Schadenart angelegt.'); await load(); labelIn.focus();
      } catch (e) { toast(e.message, true); } finally { addBtn.disabled = false; }
    }
    const defBtn = h('button', { class: 'btn', type: 'button', onclick: async () => {
      try { const r = await api('POST', '/api/damage-types/defaults', {}); toast(r.added ? `${r.added} Vorschläge ergänzt.` : 'Alle Vorschläge sind bereits vorhanden.'); load(); } catch (e) { toast(e.message, true); }
    } }, 'Vorschläge übernehmen');
    box.append(h('h1', null, 'Schadenarten'),
      h('p', { class: 'muted' }, 'Legen Sie fest, welche Schäden bei welcher Grundart möglich sind (Schadenmatrix). Im Medien-Dialog und nach der Rückgabe werden die zutreffenden Schäden per Häkchen gewählt. Schadenarten mit „macht unbrauchbar“ setzen das Exemplar auf „defekt“. Änderungen wirken sofort.'),
      h('div', { class: 'card dmg-add' },
        h('div', { class: 'metarow' }, labelIn, addBtn),
        h('div', { class: 'dmg-types' }, h('span', { class: 'muted' }, 'Gilt für:'), typeBoxes.map((x) => h('label', { class: 'check' }, x.cb, x.v)),
          h('label', { class: 'check' }, blockIn, 'macht das Medium unbrauchbar')),
        h('div', { class: 'toolbar' }, defBtn)),
      results);
    async function load() {
      try {
        const d = await api('GET', '/api/damage-types?' + qs({ all: 1, tenant: isAdmin() ? writeTenant() : '' }));
        clear(results);
        if (d.needsTenant) { results.append(h('div', { class: 'card' }, emptyBox('Bitte wählen Sie oben zuerst eine Schule aus.'))); return; }
        if (!(d.types || []).length) { results.append(h('div', { class: 'card' }, emptyBox('Noch keine Schadenarten. Übernehmen Sie die Vorschläge oder legen Sie oben eigene an.'))); return; }
        const save = async (t, patch, undo) => {
          try { await api('PUT', '/api/damage-types/' + t.id, patch); } catch (e) { toast(e.message, true); if (undo) undo(); load(); }
        };
        const rows = d.types.map((t) => {
          const types = new Set(t.itemTypes || []);
          const cells = Object.keys(TYPES).map((k) => {
            const cb = h('input', { type: 'checkbox', checked: types.has(k), 'aria-label': `${t.label}: gilt für ${TYPES[k]}`, onchange: () => {
              if (cb.checked) types.add(k); else types.delete(k);
              save(t, { itemTypes: [...types] }, () => { cb.checked = !cb.checked; });
            } });
            return h('td', { class: 'c' }, cb);
          });
          const block = h('input', { type: 'checkbox', checked: !!t.blocksUse, 'aria-label': `${t.label}: macht unbrauchbar`, onchange: () => save(t, { blocksUse: block.checked }, () => { block.checked = !block.checked; }) });
          const act = h('input', { type: 'checkbox', checked: !!t.active, 'aria-label': `${t.label}: aktiv`, onchange: () => save(t, { active: act.checked }, () => { act.checked = !act.checked; }) });
          return h('tr', { class: t.active ? '' : 'inactive' },
            h('td', null, h('strong', null, t.label), t.active ? null : [' ', badge('inaktiv')]),
            cells, h('td', { class: 'c' }, block), h('td', { class: 'c' }, act),
            h('td', { class: 'c' }, t.openCount > 0 ? h('a', { href: '#/bestand?' + qs({ damaged: 'yes' }) }, String(t.openCount)) : '0'),
            h('td', { class: 'actions' },
              h('button', { class: 'btn small', type: 'button', onclick: () => renameDialog(t) }, 'Umbenennen'), ' ',
              h('button', { class: 'btn small', type: 'button', disabled: t.openCount > 0, title: t.openCount > 0 ? 'Die Schadenart ist bei Medien erfasst. Deaktivieren Sie sie stattdessen.' : null, onclick: async () => {
                if (!(await confirmBox('Schadenart löschen', `Schadenart „${t.label}“ löschen?`, 'Löschen', true))) return;
                try { await api('DELETE', '/api/damage-types/' + t.id, {}); toast('Schadenart gelöscht.'); load(); } catch (e) { toast(e.message, true); }
              } }, 'Löschen')));
        });
        results.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data dmg-matrix' },
          h('thead', null, h('tr', null, h('th', null, 'Schadenart'), Object.values(TYPES).map((v) => h('th', { class: 'c' }, v)), h('th', { class: 'c', title: 'Macht das Medium unbrauchbar (setzt es auf defekt)' }, 'Unbrauchbar'), h('th', { class: 'c' }, 'Aktiv'), h('th', { class: 'c', title: 'Bei wie vielen Medien aktuell erfasst' }, 'Erfasst'), h('th', null, ''))),
          h('tbody', null, rows))),
        h('p', { class: 'hint' }, 'Inaktive Schadenarten können nicht mehr neu gewählt werden; bereits erfasste Schäden bleiben sichtbar, bis sie behoben sind.'));
      } catch (e) { clear(results); results.append(errorBox(e)); }
    }
    function renameDialog(t) {
      const nameIn = h('input', { type: 'text', maxlength: '80', value: t.label });
      modal({
        title: 'Schadenart umbenennen', body: h('div', { class: 'form-grid' }, field('Bezeichnung', nameIn, 'Bereits erfasste Schäden behalten ihre bisherige Bezeichnung.', 'full')),
        actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, { label: 'Speichern', kind: 'primary', onClick: async (x) => { await api('PUT', '/api/damage-types/' + t.id, { label: nameIn.value }); toast('Gespeichert.'); x.close(); load(); } }],
      });
      nameIn.focus();
    }
    await load();
  }

  // ------------------------------------------------------------------ Zwischenspeicher der Katalogdaten (Schulträger)
  // ------------------------------------------------------------------ Änderungsvorschläge (gemeinsame Katalogdaten, Version 9)
  // Katalogdaten (Titel, Autor, Beschreibung, Bild …) stehen je Titel nur einmal und werden von den Exemplaren aller Schulen verwendet.
  // Ändert ein Bibliotheksadmin Daten, die auch eine andere Schule verwendet, entscheidet ein Bibliotheksadmin dieser anderen Schule.
  const CHANGE_STATUS = { pending: ['wartet auf Bestätigung', 'warn'], approved: ['bestätigt', 'ok'], rejected: ['abgelehnt', 'bad'], withdrawn: ['zurückgezogen', ''], superseded: ['ersetzt', ''], expired: ['abgelaufen', ''] };
  const canReviewChanges = () => isAdmin() || isLibAdmin();
  function changeValue(key, v) {
    if (key === 'coverId') return v ? h('img', { class: 'cover thumb', src: '/api/images/' + encodeURIComponent(v), alt: 'Titelbild', loading: 'lazy' }) : h('span', { class: 'muted' }, '(kein Bild)');
    return v === null || v === undefined || v === '' ? h('span', { class: 'muted' }, '(leer)') : String(v);
  }
  // Zähler im Menü (offene Vorschläge zur Bestätigung bzw. eigene offene)
  async function refreshChangeBadge() {
    const a = document.querySelector('.sidenav a[data-id="aenderungen"]');
    if (!a) return;
    try {
      const c = await api('GET', '/api/meta/changes/count');
      const n = canReviewChanges() ? Number(c.review) : Number(c.mine);
      a.querySelector('.navcount')?.remove();
      if (n > 0) a.append(h('span', { class: 'navcount', title: canReviewChanges() ? 'Zur Bestätigung offen' : 'Offene Vorschläge Ihrer Schule' }, String(n)));
    } catch { /* der Zähler ist nur eine Hilfe */ }
  }
  function decisionDialog(c, approve, onDone) {
    const isSync = c.origin === 'sync';
    const forList = isSync ? (c.voteFor || []) : [];
    const note = h('textarea', { maxlength: '500', placeholder: approve ? 'Anmerkung (optional)' : 'Begründung (optional, wird der vorschlagenden Schule angezeigt)' });
    const schoolSel = isSync && approve && forList.length > 1 ? select(forList.map((t) => [t.tenantId, t.tenantName]), forList[0].tenantId) : null;
    let text;
    if (isSync) {
      text = approve
        ? `Die Änderung wird übernommen, sobald alle beteiligten Schulen (${c.schools}) bestätigt haben. Ihre Bestätigung gilt für ${forList.length === 1 ? forList[0].tenantName : 'die gewählte Schule'}.`
        : 'Eine Ablehnung beendet den Vorschlag für alle Schulen. Die bisherigen Werte bleiben unverändert.';
    } else {
      text = approve
        ? `Die Änderung wird sofort für alle ${c.copies} Exemplare an ${c.schools} Schule${c.schools === 1 ? '' : 'n'} übernommen.`
        : 'Die bisherigen Werte bleiben unverändert.';
    }
    modal({
      title: (approve ? 'Änderung bestätigen: ' : 'Änderung ablehnen: ') + c.title,
      body: h('div', null,
        h('p', null, text),
        schoolSel ? field('Bestätigung für Schule', schoolSel) : null,
        field(approve ? 'Anmerkung' : 'Begründung', note)),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: approve ? 'Bestätigen' : 'Ablehnen', kind: approve ? 'primary' : 'danger',
        onClick: async (x) => {
          const body = { note: note.value };
          if (schoolSel) body.tenant = schoolSel.value;
          const r = await api('POST', `/api/meta/changes/${c.id}/${approve ? 'approve' : 'reject'}`, body);
          x.close();
          if (!approve) toast('Änderung abgelehnt.');
          else if (isSync && r && !r.applied) toast(`Bestätigung gespeichert. Es ${r.waiting === 1 ? 'steht noch 1 Schule' : 'stehen noch ' + r.waiting + ' Schulen'} aus.`);
          else toast(isSync ? 'Alle Schulen haben bestätigt – die Änderung wurde übernommen.' : 'Änderung bestätigt und übernommen.');
          onDone();
        },
      }],
    });
  }
  function changeCard(c, onDone) {
    const [stText, stKind] = CHANGE_STATUS[c.status] || [c.status, ''];
    const rows = c.fields.map((fl) => {
      const differs = JSON.stringify(fl.current ?? null) !== JSON.stringify(fl.old ?? null);
      return h('tr', null,
        h('th', { scope: 'row' }, fl.label),
        h('td', null, changeValue(fl.key, fl.old)),
        h('td', { class: 'chg-new' }, changeValue(fl.key, fl.new)),
        c.status === 'pending' ? h('td', null, differs ? [changeValue(fl.key, fl.current), ' ', badge('inzwischen geändert', 'warn')] : h('span', { class: 'muted' }, 'unverändert')) : null);
    });
    const acts = h('div', { class: 'toolbar' });
    if (c.canDecide) {
      // Schulträger-Administration: Vorschläge aus dem Abgleich lassen sich auch ohne Zustimmung der Schulen übernehmen
      const syncAdmin = c.origin === 'sync' && isAdmin();
      if (syncAdmin) {
        acts.append(h('button', { class: 'btn primary', type: 'button', onclick: async () => {
          if (!(await confirmBox('Ohne Zustimmung der Schulen übernehmen', `Die Änderung an „${c.title}“ wird sofort für alle ${c.copies} Exemplare an ${c.schools} Schule${c.schools === 1 ? '' : 'n'} übernommen, auch wenn noch nicht alle Schulen bestätigt haben.`, 'Übernehmen'))) return;
          try { await api('POST', `/api/meta/changes/${c.id}/approve`, { direct: true }); toast('Die Änderung wurde übernommen.'); onDone(); } catch (e) { toast(e.message, true); }
        } }, 'Ohne Zustimmung der Schulen übernehmen'));
      }
      if (!syncAdmin || (c.voteFor || []).length) {
        acts.append(h('button', { class: syncAdmin ? 'btn' : 'btn primary', type: 'button', onclick: () => decisionDialog(c, true, onDone) }, syncAdmin ? 'Für eine Schule bestätigen …' : 'Bestätigen'));
      }
      acts.append(h('button', { class: 'btn', type: 'button', onclick: () => decisionDialog(c, false, onDone) }, 'Ablehnen'));
    }
    if (c.canWithdraw) {
      acts.append(h('button', { class: 'btn', type: 'button', onclick: async () => {
        if (!(await confirmBox('Vorschlag zurückziehen', `Soll die vorgeschlagene Änderung an „${c.title}“ zurückgezogen werden?`, 'Zurückziehen'))) return;
        try { await api('POST', `/api/meta/changes/${c.id}/withdraw`, {}); toast('Vorschlag zurückgezogen.'); onDone(); } catch (e) { toast(e.message, true); }
      } }, 'Zurückziehen'));
    }
    return h('div', { class: 'card chgcard' },
      h('div', { class: 'chg-head' },
        h('div', null, h('strong', null, c.title || '(ohne Titel)'), ' ', typeBadge(c.itemType), c.origin === 'sync' ? [' ', h('span', { class: 'badge ok', title: 'Entstanden im Metadaten-Manager aus dem Abgleich mit externen Quellen' }, 'Abgleich')] : null, c.invNo ? h('span', { class: 'sub mono' }, c.invNo) : null),
        badge(stText, stKind)),
      h('p', { class: 'muted' }, `${c.origin === 'sync' ? 'Vorschlag aus dem Metadaten-Abgleich' + (c.sources && c.sources.length ? ' (Quellen: ' + c.sources.join(', ') + ')' : '') + ', eingereicht von' : 'Vorschlag von'} ${c.proposedName || c.proposedBy} (${c.tenantName}) am ${fmtDateTime(c.proposedAt)}. Der Katalogsatz wird von ${c.copies} Exemplar${c.copies === 1 ? '' : 'en'} an ${c.schools} Schule${c.schools === 1 ? '' : 'n'} verwendet.`),
      c.origin === 'sync' && c.votes && c.votes.length ? h('div', { class: 'syncvotes' },
        h('strong', null, c.status === 'pending' ? 'Bestätigung durch die Schulen (alle müssen bestätigen):' : 'Bestätigungen der Schulen:'),
        h('ul', { class: 'plainlist' }, c.votes.map((v) => h('li', null,
          badge(v.approved ? 'bestätigt' : 'steht aus', v.approved ? 'ok' : 'warn'), ' ', h('strong', null, v.tenantName),
          v.approved ? ` – ${v.byName || v.by || ''}${v.byAdmin ? ' (Schulträger)' : ''}, ${fmtDateTime(v.at)}` : null,
          v.note ? ': ' + v.note : null)))) : null,
      c.stale && c.status === 'pending' ? h('p', { class: 'form-error' }, 'Der Katalogsatz wurde seit diesem Vorschlag geändert. Bitte prüfen Sie die Spalte „Aktuell“ vor der Entscheidung.') : null,
      h('div', { class: 'table-wrap' }, h('table', { class: 'data compact' },
        h('thead', null, h('tr', null, h('th', null, 'Angabe'), h('th', null, 'Bisher'), h('th', null, 'Vorschlag'), c.status === 'pending' ? h('th', null, 'Aktuell') : null)),
        h('tbody', null, rows))),
      c.status !== 'pending' && c.decidedAt ? h('p', { class: 'hint' }, `Entschieden von ${c.decidedName || c.decidedBy || '–'}${c.decidedTenantName ? ' (' + c.decidedTenantName + ')' : ''} am ${fmtDateTime(c.decidedAt)}${c.decisionNote ? ': ' + c.decisionNote : '.'}`) : null,
      acts.children.length ? acts : null);
  }
  async function viewChanges(box, params) {
    const st = { tab: params.get('tab') === 'mine' || !canReviewChanges() ? 'mine' : 'review' };
    const out = h('div');
    const tabs = h('div', { class: 'tabs', role: 'tablist' });
    box.append(h('h1', null, 'Änderungsvorschläge'),
      h('p', { class: 'muted' }, 'Katalogdaten (Titel, Autor, Beschreibung, Bild …) werden je Titel nur einmal gespeichert. Wenn eine Schule Daten ändert, die auch Exemplare anderer Schulen verwenden, muss ein Bibliotheksadmin einer dieser Schulen die Änderung bestätigen. Vorschläge aus dem Metadaten-Manager (Abgleich mit externen Quellen) müssen alle Schulen bestätigen, die den Titel besitzen; die Schulträger-Administration kann sie auch ohne Zustimmung der Schulen übernehmen. Bis dahin gelten die bisherigen Werte.'),
      canReviewChanges() ? tabs : null, out);
    async function load() {
      if (canReviewChanges()) {
        clear(tabs);
        [['review', 'Zur Bestätigung'], ['mine', 'Eigene Vorschläge']].forEach(([id, label]) => tabs.append(h('button', { type: 'button', role: 'tab', 'aria-selected': st.tab === id ? 'true' : 'false', onclick: () => { st.tab = id; load(); } }, label)));
      }
      clear(out);
      try {
        const d = await api('GET', '/api/meta/changes?' + qs({ view: st.tab }));
        if (!d.changes.length) out.append(h('div', { class: 'card' }, emptyBox(st.tab === 'review' ? 'Keine Änderungen, die auf Ihre Bestätigung warten.' : 'Es gibt keine offenen oder kürzlich entschiedenen Vorschläge Ihrer Schule.')));
        d.changes.forEach((c) => out.append(changeCard(c, () => { load(); refreshChangeBadge(); })));
      } catch (e) { out.append(errorBox(e)); }
    }
    await load();
    refreshChangeBadge();
  }

  // ------------------------------------------------------------------ Katalog-Zwischenspeicher (Schulträger)
  const blobToDataUrl = (blob) => new Promise((res, rej) => { const r = new FileReader(); r.onload = () => res(r.result); r.onerror = () => rej(new Error('Das Bild konnte nicht gelesen werden.')); r.readAsDataURL(blob); });
  // Vorhandene Bilder auf die Standardgröße bringen: Bild laden, im Browser umrechnen, ersetzen (der Server hängt die Katalogsätze um).
  async function normalizeAllImages(onProgress) {
    const failed = new Set();
    let done = 0;
    let total = null;
    for (;;) {
      const t = await api('GET', '/api/images/todo?limit=50');
      if (total === null) total = Number(t.todo) || 0;
      const ids = t.ids.filter((id) => !failed.has(id));
      if (!ids.length) break;
      for (const id of ids) {
        try {
          const res = await fetch('/api/images/' + encodeURIComponent(id), { credentials: 'same-origin' });
          if (!res.ok) throw new Error('Bild nicht abrufbar');
          const data = await standardImage(await blobToDataUrl(await res.blob()));
          await api('POST', `/api/images/${id}/normalize`, { data });
          done++;
        } catch { failed.add(id); }
        onProgress(done, failed.size, total);
      }
    }
    return { done, failed: failed.size, total: total || 0 };
  }
  // Automatische Umrechnung (ab 17.0): Schulträger-Administratoren bringen Bilder der Metadaten, die nicht Standardgröße haben, im Hintergrund auf die Standardgröße
  // (Cover-Lauf, Metadaten-Abgleich, ältere Bilder). Der Server hat keine Bildbibliothek; deshalb rechnet der Browser, solange die Seite offen ist.
  const imgAuto = { running: false, done: 0, failed: 0, total: 0 };
  async function autoNormalizeImages() {
    if (imgAuto.running || !isAdmin()) return;
    const sp = (state.me && state.me.settings && state.me.settings.image) || {};
    if (sp.auto === false) return;
    imgAuto.running = true;
    try {
      const t = await api('GET', '/api/images/todo?limit=1');
      if (!t.ids || !t.ids.length) return;
      toast('Titelbilder werden im Hintergrund auf die Standardgröße gebracht …');
      const res = await normalizeAllImages((done, failed, total) => { imgAuto.done = done; imgAuto.failed = failed; imgAuto.total = total; });
      toast(`${res.done} Titelbilder auf Standardgröße gebracht${res.failed ? `, ${res.failed} nicht möglich` : ''}.`, res.failed > 0);
    } catch { /* stilles Scheitern: die Karte „Titelbilder“ bietet die manuelle Umrechnung an */ } finally { imgAuto.running = false; }
  }
  const fmtBytes = (n) => { n = Number(n) || 0; return n >= 1048576 ? (n / 1048576).toFixed(1).replace('.', ',') + ' MB' : n >= 1024 ? Math.round(n / 1024) + ' KB' : n + ' B'; };

  // ------------------------------------------------------------------ Metadaten-Manager
  // Die Oberfläche steht in meta-manager.js (Reiter „Titel bearbeiten“, „Abgleich“, „Titelbilder“, „Zwischenspeicher“). Hier nur die Schnittstelle:
  // die Bausteine, die das Modul braucht, und die Seite, die es beim ersten Aufruf anlegt.
  let metaManagerView = null;
  function viewMetaManager(box, params) {
    if (!metaManagerView) {
      const factory = window.SamModules && window.SamModules.metaManager;
      if (!factory) {
        box.append(h('h1', null, 'Metadaten-Manager'), errorBox(new Error('Die Oberfläche des Metadaten-Managers (meta-manager.js) konnte nicht geladen werden. Bitte laden Sie die Seite neu.')));
        return null;
      }
      metaManagerView = factory({
        h, clear, api, qs, toast, field, select, badge, typeBadge, emptyBox, errorBox, coverImg, joinNice, debounce, pager, confirmBox,
        fmtDate, fmtDateTime, fmtBytes, plural, isAdmin, refreshChangeBadge, prepareImage, storeRemoteImage, normalizeAllImages, imgAuto,
      }).view;
    }
    return metaManagerView(box, params);
  }


  // ------------------------------------------------------------------ Sicherung (nur Schulträger)
  // Zeitplan, Speicherpfad, Aufbewahrung und Inhalte der automatischen Sicherung; Verlauf und vorhandene Sicherungen.
  const BACKUP_WEEKDAYS = [['1', 'Montag'], ['2', 'Dienstag'], ['3', 'Mittwoch'], ['4', 'Donnerstag'], ['5', 'Freitag'], ['6', 'Samstag'], ['7', 'Sonntag']];
  const fmtDateTimeLong = (s) => (s ? new Date(s).toLocaleString('de-DE', { weekday: 'short', day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' }) : '');
  const BK_KIND = { auto: 'nach Zeitplan', manual: 'manuell', 'pre-restore': 'vor Wiederherstellung' };
  function bkRunKind(r) {
    const op = r.operation === 'restore' ? 'Wiederherstellung' : r.operation === 'preview' ? 'Vorschau' : 'Sicherung';
    return op + ' · ' + (BK_KIND[r.kind] || r.kind) + (r.kind === 'auto' ? '' : ' (' + r.startedBy + ')');
  }
  function bkPlanText(t) {
    if (!t.enabled) return 'kein eigener Zeitplan';
    if (t.mode === 'hours') return 'alle ' + t.everyHours + ' Std.';
    if (t.mode === 'weekly') return 'wöchentlich, ' + (BACKUP_WEEKDAYS.find((x) => x[0] === String(t.weekday)) || ['', ''])[1] + ' ' + t.atTime;
    return 'täglich ' + t.atTime;
  }
  const bkKeepText = (n, days) => 'neueste ' + n + (days ? ', höchstens ' + days + ' Tage' : '');
  async function viewBackup(box) {
    const out = h('div');
    box.append(h('h1', null, 'Sicherung'),
      h('p', { class: 'muted' }, 'Die Gesamtsicherung sichert die ganze Datenbank (und auf Wunsch die Konfiguration) automatisch in einen Ordner auf dem Server. Sie legen fest, wie oft gesichert wird, wohin und was enthalten sein soll. Jede Sicherung ist ein eigener Ordner mit Prüfsummen; ältere Sicherungen werden nach Anzahl und Alter automatisch gelöscht. Zusätzlich hat jede Schule eigene Sicherungen (Revisionen), die sich einzeln zurückspielen lassen, ohne andere Schulen zu berühren – siehe „Sicherung der Schule“ und die Übersicht unten.'), out);
    let pollTimer = null;
    let runLine = null;

    function poll() {
      clearTimeout(pollTimer);
      pollTimer = setTimeout(async () => {
        if (!box.isConnected) return;
        try {
          const st = await api('GET', '/api/admin/backup/status');
          if (st.running) { if (runLine) runLine.textContent = 'Sicherung läuft: ' + (st.phase || 'bitte warten') + ' …'; poll(); return; }
          const r = st.lastRun;
          if (r) toast(r.status === 'ok' ? 'Sicherung abgeschlossen: ' + r.message : 'Sicherung fehlgeschlagen: ' + r.message, r.status !== 'ok');
          await load();
        } catch (e) { if (box.isConnected) poll(); }
      }, 2000);
    }

    async function load() {
      let d;
      try { d = await api('GET', '/api/admin/backup'); } catch (e) { clear(out); out.append(errorBox(e)); return; }
      draw(d);
      if (d.state.running) poll();
    }

    function draw(d) {
      const s = d.settings;
      const running = !!d.state.running;
      clear(out);
      const labelOf = new Map(d.contents.map((c) => [c.key, c.label]));

      // ---- Zustand
      const last = d.lastRun;
      const lastBadge = !last ? null : last.status === 'ok' ? badge('erfolgreich', 'ok') : last.status === 'running' ? badge('läuft', 'warn') : badge('fehlgeschlagen', 'bad');
      const nextTxt = !s.enabled ? 'ausgeschaltet' : (new Date(d.nextRun) <= new Date(d.serverNow) ? 'fällig' : fmtDateTimeLong(d.nextRun));
      const totalBytes = d.files.reduce((a, f) => a + Number(f.bytes || 0), 0);
      runLine = h('p', { class: 'hint', 'aria-live': 'polite' }, running ? 'Sicherung läuft: ' + (d.state.phase || 'bitte warten') + ' …' : '');
      const runBtn = h('button', { class: 'btn primary', type: 'button', disabled: running }, 'Gesamtsicherung jetzt');
      const runDesc = h('input', { type: 'text', maxlength: '300', placeholder: 'Beschreibung/Anlass (optional), z. B. „Vor dem Update“', 'aria-label': 'Beschreibung der Sicherung', class: 'bk-desc' });
      runBtn.addEventListener('click', async () => {
        runBtn.disabled = true;
        try { await api('POST', '/api/admin/backup/run', { description: runDesc.value.trim() }); toast('Sicherung gestartet.'); runDesc.value = ''; await load(); poll(); /* auch bei sehr kurzen Läufen das Ergebnis melden */ } catch (e) { toast(e.message, true); runBtn.disabled = false; }
      });
      if (d.tools.warning) out.append(h('div', { class: 'card bk-warn', role: 'alert' }, h('strong', null, 'Achtung: '), d.tools.warning));
      if (d.path.error) out.append(h('div', { class: 'card bk-warn', role: 'alert' }, h('strong', null, 'Speicherpfad: '), d.path.error));
      out.append(h('div', { class: 'card' },
        h('div', { class: 'stats' },
          h('div', { class: 'stat' }, h('span', { class: 'num sm' }, last ? fmtDateTime(last.startedAt) : 'noch keine'), h('span', { class: 'lbl' }, ['Letzte Sicherung ', lastBadge])),
          h('div', { class: 'stat' }, h('span', { class: 'num sm' }, nextTxt), h('span', { class: 'lbl' }, 'Nächste Sicherung (Serverzeit)')),
          h('div', { class: 'stat' }, h('span', { class: 'num' }, String(d.files.length)), h('span', { class: 'lbl' }, 'Sicherungen im Ordner (' + fmtBytes(totalBytes) + ')')),
          h('div', { class: 'stat' }, h('span', { class: 'num sm' }, d.path.freeBytes == null ? 'unbekannt' : fmtBytes(d.path.freeBytes)), h('span', { class: 'lbl' }, 'Freier Platz im Speicherpfad'))),
        last && last.status === 'failed' ? h('p', { class: 'form-error' }, 'Letzter Lauf: ' + last.message) : null,
        h('div', { class: 'toolbar toolbar-top' }, runDesc, runBtn, h('span', { class: 'hint' }, 'Es gelten die gespeicherten Einstellungen.')), runLine));

      // ---- Einstellungen
      const enabled = h('input', { type: 'checkbox', checked: !!s.enabled });
      const hoursIn = h('input', { type: 'number', min: '1', max: '168', step: '1', value: String(s.everyHours), required: true });
      const timeIn = h('input', { type: 'time', value: s.atTime, required: true });
      const dayIn = select(BACKUP_WEEKDAYS, String(s.weekday));
      const hoursF = field('Alle … Stunden', hoursIn, 'Von der letzten Sicherung an gerechnet (1 bis 168).');
      const timeF = field('Uhrzeit', timeIn, 'Serverzeit.');
      const dayF = field('Wochentag', dayIn);
      const modeSel = select([['hours', 'Alle paar Stunden'], ['daily', 'Täglich'], ['weekly', 'Wöchentlich']], s.mode, () => syncMode());
      function syncMode() { hoursF.hidden = modeSel.value !== 'hours'; timeF.hidden = modeSel.value === 'hours'; dayF.hidden = modeSel.value !== 'weekly'; }
      const pathIn = h('input', { type: 'text', class: 'mono', maxlength: '500', value: s.path, placeholder: d.defaults.path, autocomplete: 'off', spellcheck: 'false' });
      const pathOut = h('p', { class: 'hint', 'aria-live': 'polite' });
      const checkBtn = h('button', { class: 'btn', type: 'button' }, 'Pfad prüfen');
      checkBtn.addEventListener('click', async () => {
        checkBtn.disabled = true;
        try {
          const r = await api('POST', '/api/admin/backup/check', { path: pathIn.value.trim() });
          fill(pathOut, r.ok ? badge('in Ordnung', 'ok') : badge('nicht nutzbar', 'bad'), ' ', r.message, r.ok && r.freeBytes != null ? ` Freier Platz: ${fmtBytes(r.freeBytes)}.` : '');
        } catch (e) { fill(pathOut, badge('Fehler', 'bad'), ' ', e.message); } finally { checkBtn.disabled = false; }
      });
      const keepIn = h('input', { type: 'number', min: '1', max: '365', step: '1', value: String(s.keepCount), required: true });
      const keepDaysIn = h('input', { type: 'number', min: '0', max: '3650', step: '1', value: String(s.keepDays || 0) });
      const tKeepIn = h('input', { type: 'number', min: '1', max: '365', step: '1', value: String(s.tenantKeepCount || 14), required: true });
      const tKeepDaysIn = h('input', { type: 'number', min: '0', max: '3650', step: '1', value: String(s.tenantKeepDays || 0) });
      const tWithFull = h('input', { type: 'checkbox', checked: !!s.tenantWithFull });

      const boxes = new Map();
      const contentRows = d.contents.map((c) => {
        const cb = h('input', { type: 'checkbox', checked: s.contents.includes(c.key), 'data-key': c.key });
        boxes.set(c.key, cb);
        const row = h('label', { class: 'bk-content' }, cb, h('span', null,
          h('span', { class: 't' }, c.label), c.bytes != null ? h('span', { class: 'sz' }, ' · ' + fmtBytes(c.bytes)) : null,
          h('span', { class: 'hint' }, c.help)));
        return row;
      });
      function syncContents() {
        const cat = boxes.get('catalog').checked;
        d.contents.forEach((c, i) => {
          if (!c.db || c.key === 'catalog') return;
          const cb = boxes.get(c.key);
          if (!cat) cb.checked = false;
          cb.disabled = !cat;
          contentRows[i].classList.toggle('off', !cat);
        });
      }
      boxes.get('catalog').addEventListener('change', syncContents);

      const err = h('div', { class: 'form-error', role: 'alert' });
      const saveBtn = h('button', { class: 'btn primary', type: 'button' }, 'Einstellungen speichern');
      saveBtn.addEventListener('click', async () => {
        err.textContent = '';
        const contents = d.contents.filter((c) => boxes.get(c.key).checked).map((c) => c.key);
        // Felder, die zum gewählten Intervall nicht gehören, sind verborgen: ihr gespeicherter Wert wird unverändert mitgeschickt (ein vergessener Wert darf das Speichern nicht blockieren)
        const body = { enabled: enabled.checked, mode: modeSel.value, everyHours: modeSel.value === 'hours' ? Number(hoursIn.value) : s.everyHours, atTime: modeSel.value === 'hours' ? s.atTime : timeIn.value,
          weekday: modeSel.value === 'weekly' ? Number(dayIn.value) : s.weekday, path: pathIn.value.trim(), keepCount: Number(keepIn.value), contents,
          keepDays: Number(keepDaysIn.value || 0), tenantKeepCount: Number(tKeepIn.value), tenantKeepDays: Number(tKeepDaysIn.value || 0), tenantWithFull: tWithFull.checked };
        saveBtn.disabled = true;
        try {
          const r = await api('PUT', '/api/admin/backup', body);
          if (r.check && !r.check.ok) toast('Gespeichert, aber der Speicherpfad ist nicht nutzbar: ' + r.check.message, true);
          else toast('Einstellungen gespeichert.');
          await load();
        } catch (e) { err.textContent = e.message; saveBtn.disabled = false; }
      });
      out.append(h('div', { class: 'card' }, h('h2', { class: 'first' }, 'Einstellungen'),
        h('div', { class: 'form-grid' },
          h('div', { class: 'field full' }, h('label', { class: 'check' }, enabled, h('strong', null, 'Automatische Sicherung einschalten')),
            h('div', { class: 'hint' }, 'Ausgeschaltet bleibt „Jetzt sichern“ trotzdem möglich. Wurde ein geplanter Zeitpunkt verpasst (Server war aus), wird die Sicherung beim nächsten Start nachgeholt.')),
          field('Intervall', modeSel), h('div'),
          hoursF, timeF, dayF,
          h('div', { class: 'field full' }, h('label', { for: 'bk-path' }, 'Speicherpfad'), (pathIn.id = 'bk-path', pathIn),
            h('div', { class: 'hint' }, 'Leer = Standardpfad: ' + d.defaults.path + (d.platform === 'linux' ? '. Unter Linux darf der Dienst nur /var/lib/bibliothek beschreiben; für andere Pfade muss ReadWritePaths= in der Dienstdatei ergänzt werden (siehe README).' : '.')),
            h('div', { class: 'toolbar toolbar-top' }, checkBtn), pathOut),
          field('Aufbewahrung: Anzahl Sicherungen', keepIn, 'Es bleiben die neuesten n Sicherungen erhalten, ältere werden nach jeder erfolgreichen Sicherung gelöscht.'),
          field('Aufbewahrung: höchstens … Tage', keepDaysIn, 'Ältere Gesamtsicherungen werden gelöscht (0 = nur nach Anzahl). Die neueste bleibt immer.')),
        h('h3', null, 'Inhalt der Sicherung'),
        h('div', { class: 'bk-contents' }, contentRows),
        h('h3', null, 'Sicherung je Schule (Revisionen)'),
        h('div', { class: 'form-grid' },
          h('div', { class: 'field full' }, h('label', { class: 'check' }, tWithFull, h('strong', null, 'Bei jeder Gesamtsicherung zusätzlich jede Schule einzeln sichern')),
            h('div', { class: 'hint' }, 'Dann lässt sich jede Schule zu jedem Sicherungszeitpunkt einzeln zurückspielen. Braucht zusätzlichen Platz (etwa noch einmal die Größe der Datenbank). Eigene Zeitpläne der Schulen bleiben davon unberührt.')),
          field('Voreinstellung: Revisionen je Schule', tKeepIn, 'Gilt für Schulen ohne eigene Angabe.'),
          field('Voreinstellung: höchstens … Tage', tKeepDaysIn, '0 = nur nach Anzahl. Die neueste Revision bleibt immer.')),
        h('div', { class: 'toolbar toolbar-top' }, saveBtn), err));
      syncMode(); syncContents();

      // ---- Verlauf
      out.append(h('h2', null, 'Verlauf'));
      if (!d.runs.length) out.append(h('div', { class: 'card' }, emptyBox('Es wurde noch keine Sicherung ausgeführt.')));
      else out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data compact' },
        h('thead', null, h('tr', null, h('th', null, 'Beginn'), h('th', null, 'Bereich'), h('th', null, 'Art'), h('th', null, 'Ergebnis'), h('th', null, 'Hinweis'), h('th', null, 'Größe'))),
        h('tbody', null, d.runs.map((r) => h('tr', null,
          h('td', null, fmtDateTime(r.startedAt)),
          h('td', null, r.scope === 'tenant' ? 'Schule ' + (r.tenantName || r.tenantId) : 'Gesamt'),
          h('td', null, bkRunKind(r)),
          h('td', null, r.status === 'ok' ? badge('erfolgreich', 'ok') : r.status === 'running' ? badge('läuft', 'warn') : badge('fehlgeschlagen', 'bad')),
          h('td', null, r.message || '', r.description ? h('div', { class: 'hint' }, r.description) : null),
          h('td', null, r.sizeBytes != null ? fmtBytes(r.sizeBytes) : '')))))));

      // ---- vorhandene Sicherungen
      out.append(h('h2', null, 'Vorhandene Sicherungen'),
        h('p', { class: 'hint' }, 'Ordner: ' + (d.path.resolved || d.defaults.path)));
      if (!d.files.length) out.append(h('div', { class: 'card' }, emptyBox(d.path.exists ? 'Im Speicherpfad liegt noch keine vollständige Sicherung.' : 'Der Ordner wird bei der ersten Sicherung angelegt.')));
      else out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data compact' },
        h('thead', null, h('tr', null, h('th', null, 'Erstellt'), h('th', null, 'Inhalt'), h('th', null, 'Größe'), h('th', null, 'Version'), h('th', null, 'Prüfung'), h('th', null, ''))),
        h('tbody', null, d.files.map((f) => {
          const verifyOut = h('div', { class: 'hint', 'aria-live': 'polite' });
          const ver = h('button', { class: 'btn small', type: 'button' }, 'Prüfen');
          ver.addEventListener('click', async () => {
            ver.disabled = true;
            try { const r = await api('POST', '/api/admin/backup/files/' + encodeURIComponent(f.name) + '/verify', {}); fill(verifyOut, r.ok ? badge('Prüfsummen in Ordnung', 'ok') : badge('beschädigt', 'bad'), r.ok ? '' : ' ' + r.problems.join('; ')); } catch (e) { fill(verifyOut, badge('Fehler', 'bad'), ' ', e.message); } finally { ver.disabled = false; }
          });
          const dl = h('a', { class: 'btn small', href: '/api/admin/backup/files/' + encodeURIComponent(f.name) + '/download', download: f.name + '.zip' }, 'Herunterladen');
          const del = h('button', { class: 'btn small danger', type: 'button', 'aria-label': 'Sicherung ' + f.name + ' löschen' }, 'Löschen');
          del.addEventListener('click', async () => {
            if (!(await confirmBox('Sicherung löschen', `Die Sicherung vom ${fmtDateTime(f.createdAt)} (${f.name}) endgültig löschen?`, 'Löschen', true))) return;
            try { await api('DELETE', '/api/admin/backup/files/' + encodeURIComponent(f.name), {}); toast('Sicherung gelöscht.'); await load(); } catch (e) { toast(e.message, true); }
          });
          return h('tr', null,
            h('td', null, fmtDateTime(f.createdAt), f.description ? h('div', null, f.description) : null, h('div', { class: 'hint mono' }, f.name)),
            h('td', null, f.contents.map((k) => labelOf.get(k) || k).join(', ')),
            h('td', null, fmtBytes(f.bytes)),
            h('td', null, f.version + (f.schemaVersion ? ' (Schema ' + f.schemaVersion + ')' : '')),
            h('td', null, f.hasDatabase ? (f.verified ? badge('Datenbank geprüft', 'ok') : badge('nicht gegengeprüft', 'warn')) : badge('nur Dateien'),
              h('div', { class: 'hint mono', title: 'SHA-256 der Revision: ' + f.checksum }, 'Prüfsumme ' + String(f.checksum || '').slice(0, 12) + '…'), verifyOut),
            h('td', { class: 'nowrap' }, ver, ' ', dl, ' ', del));
        })))));

      // ---- Schulen
      out.append(h('h2', null, 'Sicherungen der Schulen'),
        h('p', { class: 'hint' }, 'Jede Schule hat eigene Revisionen unter ' + (d.path.resolved || d.defaults.path) + '/mandanten/<schule>. Zeitplan, Aufbewahrung, Vorschau und Wiederherstellung je Schule: über „Öffnen“ (wählt die Schule oben aus).'));
      if (!d.schools.length) out.append(h('div', { class: 'card' }, emptyBox('Es sind keine Schulen angelegt.')));
      else out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data compact' },
        h('thead', null, h('tr', null, h('th', null, 'Schule'), h('th', null, 'Zeitplan'), h('th', null, 'Aufbewahrung'), h('th', null, 'Revisionen'), h('th', null, 'Neueste'), h('th', null, 'Letzter Lauf'), h('th', null, ''))),
        h('tbody', null, d.schools.map((t) => {
          const open = h('button', { class: 'btn small', type: 'button' }, 'Öffnen');
          open.addEventListener('click', async () => { if (state.me.actingTenant !== t.id) await setActingTenant(t.id); location.hash = '#/schulsicherung'; });
          return h('tr', null,
            h('td', null, t.name, t.active ? null : h('div', { class: 'hint' }, 'inaktiv')),
            h('td', null, bkPlanText(t)),
            h('td', null, bkKeepText(t.keepCount, t.keepDays) + (t.ownRetention ? '' : ' (Voreinstellung)')),
            h('td', null, String(t.revisions) + (t.bytes ? ' · ' + fmtBytes(t.bytes) : '')),
            h('td', null, t.latest ? fmtDateTime(t.latest) : '–'),
            h('td', null, !t.lastStatus ? '–' : t.lastStatus === 'ok' ? badge('erfolgreich', 'ok') : t.lastStatus === 'running' ? badge('läuft', 'warn') : h('span', { title: t.lastMessage }, badge('fehlgeschlagen', 'bad'))),
            h('td', null, open));
        })))));

      // ---- Hinweise
      out.append(h('div', { class: 'card' }, h('h2', { class: 'first' }, 'Hinweise'),
        h('ul', { class: 'plain' },
          h('li', null, 'Die Sicherung enthält personenbezogene Daten (Benutzer, Ausleihen, Protokoll). Der Speicherpfad sollte nur für Administratoren lesbar sein.'),
          h('li', null, 'Direkt eingetragene Kennwörter und API-Schlüssel werden in der Sicherung durch leere Werte ersetzt; Zugangsdaten aus der Umgebungsdatei (systemd) bzw. secrets.env werden nicht gesichert. Den Notfallzugang (Code und Zustand) enthält keine Sicherung.'),
          h('li', null, 'Eine Kopie auf einen anderen Rechner oder ein anderes Laufwerk (z. B. per Freigabe als Speicherpfad) schützt auch vor Ausfall dieses Servers.'),
          h('li', null, 'Gesamtsicherung zurückspielen: Skript Restore-Bibliothek.ps1 im Programmordner (Anleitung im README, Abschnitt „Sicherung“). Es prüft zuerst die Prüfsummen. Mit -ExtractTenant <schule> löst es eine einzelne Schule aus einer Gesamtsicherung als Revision heraus.'),
          h('li', null, 'Eine einzelne Schule zurückspielen: Seite „Sicherung der Schule“ (Vorschau, danach Wiederherstellung; vorher wird automatisch der aktuelle Stand gesichert). Andere Schulen bleiben dabei unverändert.'))));
    }
    await load();
  }

  // ------------------------------------------------------------------ Sicherung der Schule (Bibliotheksadmin der Schule, Schulträger für die gewählte Schule)
  // Revisionen nur dieser Schule: anlegen (mit Beschreibung), Zeitplan und Aufbewahrung, Liste mit Prüfsumme, Download, Vorschau (Trockenlauf)
  // und Wiederherstellung. Andere Schulen werden dabei nie verändert; vor jeder Wiederherstellung sichert der Server den aktuellen Stand.
  async function viewSchoolBackup(box) {
    const tenant = isAdmin() ? writeTenant() : state.me.tenantId;
    box.append(h('h1', null, 'Sicherung der Schule'));
    if (!tenant) { box.append(h('div', { class: 'card' }, emptyBox('Bitte wählen Sie oben zuerst eine Schule aus.'))); return; }
    const P = (path) => path + (isAdmin() ? '?' + qs({ tenant }) : '');
    const out = h('div');
    box.append(h('p', { class: 'muted' }, 'Hier sichern Sie nur die Daten dieser Schule (Bestand, Benutzer, Rechte, Ausleihen, Titelbilder, Protokoll) als Revision und spielen eine Revision bei Bedarf zurück. Andere Schulen bleiben dabei unverändert. Vor dem Zurückspielen sehen Sie in einer Vorschau, was sich ändern würde; der aktuelle Stand wird vorher automatisch gesichert.'), out);
    let pollTimer = null;
    let waitFor = null; // { type, name, onDone }

    function poll() {
      clearTimeout(pollTimer);
      pollTimer = setTimeout(async () => {
        if (!box.isConnected) return;
        let st;
        try { st = await api('GET', P('/api/backup/school/status')); } catch { if (box.isConnected) poll(); return; }
        if (st.job.running) { const l = out.querySelector('.bk-run-line'); if (l) l.textContent = (st.job.own ? '' : '') + (st.job.phase || 'Bitte warten') + ' …'; poll(); return; }
        const w = waitFor; waitFor = null;
        if (w && st.result && st.result.type === w.type && (!w.name || st.result.name === w.name)) { w.onDone(st.result); return; }
        if (st.result && st.result.type === 'tenant') toast(st.result.ok ? 'Sicherung abgeschlossen: ' + st.result.message : 'Sicherung fehlgeschlagen: ' + st.result.message, !st.result.ok);
        await load();
      }, 1500);
    }

    async function load() {
      let d;
      try { d = await api('GET', P('/api/backup/school')); } catch (e) { clear(out); out.append(errorBox(e)); return; }
      draw(d);
      if (d.job.running) poll();
    }

    function reportTable(rep) {
      const rows = rep.parts.filter((p) => p.inserted + p.updated + p.deleted + p.rejected + p.conflicts + p.nullified > 0);
      return h('div', null,
        h('div', { class: 'stats' },
          h('div', { class: 'stat' }, h('span', { class: 'num' }, String(rep.totals.inserted)), h('span', { class: 'lbl' }, 'neu')),
          h('div', { class: 'stat' }, h('span', { class: 'num' }, String(rep.totals.updated)), h('span', { class: 'lbl' }, 'geändert')),
          h('div', { class: 'stat' }, h('span', { class: 'num' }, String(rep.totals.deleted)), h('span', { class: 'lbl' }, 'gelöscht')),
          h('div', { class: 'stat' }, h('span', { class: 'num' }, String(rep.totals.unchanged)), h('span', { class: 'lbl' }, 'unverändert')),
          h('div', { class: 'stat' }, h('span', { class: 'num' }, String(rep.totals.skipped)), h('span', { class: 'lbl' }, 'übersprungen'))),
        rows.length ? h('div', { class: 'table-wrap' }, h('table', { class: 'data compact' },
          h('thead', null, h('tr', null, h('th', null, 'Bereich'), h('th', null, 'neu'), h('th', null, 'geändert'), h('th', null, 'gelöscht'), h('th', null, 'übersprungen'))),
          h('tbody', null, rows.map((p) => h('tr', null, h('td', null, p.label), h('td', null, String(p.inserted)), h('td', null, String(p.updated)),
            h('td', null, p.deleted ? h('strong', null, String(p.deleted)) : '0'), h('td', null, String(p.rejected + p.conflicts))))))) : h('p', null, 'Keine Unterschiede: Der aktuelle Stand entspricht der Revision.'),
        rep.warnings.length ? h('ul', { class: 'plain hint' }, rep.warnings.map((w) => h('li', null, w))) : null,
        rep.missingParts.length ? h('p', { class: 'hint' }, 'Nicht in der Revision enthalten (bleibt unverändert): ' + rep.missingParts.join(', ') + '.') : null);
    }

    function startPreview(rev, d) {
      waitFor = { type: 'preview', name: rev.name, onDone: (res) => showPreview(rev, res, d) };
      api('POST', P('/api/backup/school/revisions/' + encodeURIComponent(rev.name) + '/preview'), {})
        .then(() => { toast('Vorschau wird berechnet …'); poll(); })
        .catch((e) => { waitFor = null; toast(e.message, true); });
    }

    function showPreview(rev, res, d) {
      load();
      if (!res.ok) { toast('Vorschau nicht möglich: ' + res.message, true); return; }
      const ack = h('input', { type: 'checkbox' });
      const why = h('input', { type: 'text', maxlength: '300', placeholder: 'z. B. versehentlich gelöschte Medien' });
      modal({
        title: 'Vorschau: Wiederherstellung von ' + d.tenant.name, wide: true,
        body: h('div', null,
          h('p', null, 'Revision vom ', h('strong', null, fmtDateTime(rev.createdAt)), rev.description ? ' – ' + rev.description : '', '. So würde sich der aktuelle Stand der Schule ändern (es wurde noch nichts geändert):'),
          reportTable(res.report),
          h('div', { class: 'card bk-warn' }, 'Vor der Wiederherstellung wird automatisch eine Revision des aktuellen Stands angelegt; damit lässt sich der Schritt rückgängig machen. Ausleihen, Vormerkungen und Änderungen nach dem Zeitpunkt der Revision gehen sonst verloren. Andere Schulen bleiben unverändert.'),
          field('Anlass (für das Protokoll)', why),
          h('label', { class: 'check' }, ack, ' Ich habe die Vorschau geprüft und möchte diese Schule auf den Stand der Revision zurücksetzen.')),
        actions: [
          { label: 'Abbrechen', onClick: (x) => x.close() },
          { label: 'Jetzt wiederherstellen', kind: 'danger', onClick: async (x) => {
            if (!ack.checked) throw new Error('Bitte bestätigen Sie, dass Sie die Vorschau geprüft haben.');
            await api('POST', P('/api/backup/school/revisions/' + encodeURIComponent(rev.name) + '/restore'), { previewId: res.id, description: why.value.trim() });
            x.close();
            toast('Wiederherstellung läuft …');
            waitFor = { type: 'restore', name: rev.name, onDone: (r2) => {
              load();
              if (!r2.ok) { toast('Wiederherstellung fehlgeschlagen: ' + r2.message, true); return; }
              modal({ title: 'Wiederherstellung abgeschlossen', wide: true, body: h('div', null, h('p', null, 'Die Schule hat jetzt den Stand der Revision vom ' + fmtDateTime(rev.createdAt) + '. Der vorherige Stand ist als Revision ', h('span', { class: 'mono' }, r2.report.preRestore), ' gesichert.'), reportTable(r2.report)), actions: [{ label: 'OK', kind: 'primary', onClick: (y) => y.close() }] });
            } };
            await load(); poll();
          } },
        ],
      });
    }

    function draw(d) {
      clear(out);
      const s = d.settings;
      const running = !!d.job.running;
      const revs = d.revisions;
      const total = revs.reduce((a, r) => a + Number(r.bytes || 0), 0);
      if (d.pathError) out.append(h('div', { class: 'card bk-warn', role: 'alert' }, h('strong', null, 'Speicherort: '), d.pathError));
      // ---- Zustand und „jetzt sichern“
      const runDesc = h('input', { type: 'text', maxlength: '300', placeholder: 'Beschreibung/Anlass (optional), z. B. „Vor der Inventur“', 'aria-label': 'Beschreibung der Revision', class: 'bk-desc' });
      const runBtn = h('button', { class: 'btn primary', type: 'button', disabled: running || !d.pathOk }, 'Jetzt sichern');
      runBtn.addEventListener('click', async () => {
        runBtn.disabled = true;
        try { await api('POST', P('/api/backup/school/run'), { description: runDesc.value.trim() }); toast('Sicherung gestartet.'); await load(); poll(); } catch (e) { toast(e.message, true); runBtn.disabled = false; }
      });
      out.append(h('div', { class: 'card' },
        h('div', { class: 'stats' },
          h('div', { class: 'stat' }, h('span', { class: 'num sm' }, revs.length ? fmtDateTime(revs[0].createdAt) : 'noch keine'), h('span', { class: 'lbl' }, 'Neueste Revision')),
          h('div', { class: 'stat' }, h('span', { class: 'num sm' }, !s.enabled ? 'kein Zeitplan' : (new Date(d.nextRun) <= new Date(d.serverNow) ? 'fällig' : fmtDateTimeLong(d.nextRun))), h('span', { class: 'lbl' }, 'Nächste geplante Sicherung')),
          h('div', { class: 'stat' }, h('span', { class: 'num' }, String(revs.length)), h('span', { class: 'lbl' }, 'Revisionen (' + fmtBytes(total) + ')')),
          h('div', { class: 'stat' }, h('span', { class: 'num sm' }, bkKeepText(s.effectiveKeepCount, s.effectiveKeepDays)), h('span', { class: 'lbl' }, 'Aufbewahrung'))),
        d.defaults.withFull ? h('p', { class: 'hint' }, 'Zusätzlich legt jede Gesamtsicherung des Schulträgers eine Revision dieser Schule an.') : null,
        h('div', { class: 'toolbar toolbar-top' }, runDesc, runBtn),
        h('p', { class: 'hint bk-run-line', 'aria-live': 'polite' }, running ? (d.job.phase || 'Bitte warten') + ' …' : '')));

      // ---- Revisionen
      out.append(h('h2', null, 'Revisionen'));
      if (!revs.length) out.append(h('div', { class: 'card' }, emptyBox('Für diese Schule gibt es noch keine Revision.')));
      else out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data compact' },
        h('thead', null, h('tr', null, h('th', null, 'Erstellt'), h('th', null, 'Anlass'), h('th', null, 'Inhalt'), h('th', null, 'Größe'), h('th', null, 'Prüfsumme'), h('th', null, ''))),
        h('tbody', null, revs.map((r) => {
          const vOut = h('div', { class: 'hint', 'aria-live': 'polite' });
          const ver = h('button', { class: 'btn small', type: 'button' }, 'Prüfen');
          ver.addEventListener('click', async () => {
            ver.disabled = true;
            try { const x = await api('POST', P('/api/backup/school/revisions/' + encodeURIComponent(r.name) + '/verify'), {}); fill(vOut, x.ok ? badge('in Ordnung', 'ok') : badge('beschädigt', 'bad'), x.ok ? '' : ' ' + x.problems.join('; ')); } catch (e) { fill(vOut, badge('Fehler', 'bad'), ' ', e.message); } finally { ver.disabled = false; }
          });
          const dl = h('a', { class: 'btn small', href: P('/api/backup/school/revisions/' + encodeURIComponent(r.name) + '/download'), download: r.name + '.zip' }, 'Herunterladen');
          const rs = h('button', { class: 'btn small', type: 'button', disabled: running }, 'Wiederherstellen …');
          rs.addEventListener('click', () => startPreview(r, d));
          const del = h('button', { class: 'btn small danger', type: 'button', 'aria-label': 'Revision ' + r.name + ' löschen' }, 'Löschen');
          del.addEventListener('click', async () => {
            if (!(await confirmBox('Revision löschen', `Die Revision vom ${fmtDateTime(r.createdAt)} endgültig löschen?`, 'Löschen', true))) return;
            try { await api('DELETE', P('/api/backup/school/revisions/' + encodeURIComponent(r.name)), {}); toast('Revision gelöscht.'); await load(); } catch (e) { toast(e.message, true); }
          });
          const labelOf = new Map(d.contents.map((c) => [c.key, c.label]));
          return h('tr', null,
            h('td', null, fmtDateTime(r.createdAt), h('div', { class: 'hint mono' }, r.name)),
            h('td', null, r.kind === 'pre-restore' ? badge('vor Wiederherstellung', 'warn') : badge(BK_KIND[r.kind] || r.kind), r.description ? h('div', null, r.description) : null, r.startedBy && r.startedBy !== 'system' ? h('div', { class: 'hint' }, r.startedBy) : null),
            h('td', null, r.contents.map((k) => labelOf.get(k) || k).join(', '), h('div', { class: 'hint' }, r.rows + ' Datensätze')),
            h('td', null, fmtBytes(r.bytes)),
            h('td', null, h('span', { class: 'mono', title: 'SHA-256: ' + r.checksum }, String(r.checksum).slice(0, 12) + '…'), vOut),
            h('td', { class: 'nowrap' }, ver, ' ', dl, ' ', rs, ' ', del));
        })))));

      // ---- Zeitplan und Aufbewahrung
      const enabled = h('input', { type: 'checkbox', checked: !!s.enabled });
      const hoursIn = h('input', { type: 'number', min: '1', max: '168', step: '1', value: String(s.everyHours), required: true });
      const timeIn = h('input', { type: 'time', value: s.atTime, required: true });
      const dayIn = select(BACKUP_WEEKDAYS, String(s.weekday));
      const hoursF = field('Alle … Stunden', hoursIn, '1 bis 168.');
      const timeF = field('Uhrzeit', timeIn, 'Serverzeit.');
      const dayF = field('Wochentag', dayIn);
      const modeSel = select([['hours', 'Alle paar Stunden'], ['daily', 'Täglich'], ['weekly', 'Wöchentlich']], s.mode, () => syncMode());
      function syncMode() { hoursF.hidden = modeSel.value !== 'hours'; timeF.hidden = modeSel.value === 'hours'; dayF.hidden = modeSel.value !== 'weekly'; }
      const keepIn = h('input', { type: 'number', min: '1', max: '365', step: '1', value: s.keepCount == null ? '' : String(s.keepCount), placeholder: String(d.defaults.keepCount) });
      const keepDaysIn = h('input', { type: 'number', min: '0', max: '3650', step: '1', value: s.keepDays == null ? '' : String(s.keepDays), placeholder: String(d.defaults.keepDays) });
      const boxes = new Map();
      const contentRows = d.contents.map((c) => {
        const cb = h('input', { type: 'checkbox', checked: s.contents.includes(c.key), disabled: !!c.required });
        boxes.set(c.key, cb);
        return h('label', { class: 'bk-content' + (c.required ? ' off' : '') }, cb, h('span', null, h('span', { class: 't' }, c.label), h('span', { class: 'hint' }, c.help)));
      });
      const err = h('div', { class: 'form-error', role: 'alert' });
      const saveBtn = h('button', { class: 'btn primary', type: 'button' }, 'Speichern');
      saveBtn.addEventListener('click', async () => {
        err.textContent = '';
        const body = { enabled: enabled.checked, mode: modeSel.value, everyHours: modeSel.value === 'hours' ? Number(hoursIn.value) : s.everyHours, atTime: modeSel.value === 'hours' ? s.atTime : timeIn.value,
          weekday: modeSel.value === 'weekly' ? Number(dayIn.value) : s.weekday, keepCount: keepIn.value === '' ? '' : Number(keepIn.value), keepDays: keepDaysIn.value === '' ? '' : Number(keepDaysIn.value),
          contents: d.contents.filter((c) => boxes.get(c.key).checked).map((c) => c.key) };
        saveBtn.disabled = true;
        try { await api('PUT', P('/api/backup/school'), body); toast('Gespeichert.'); await load(); } catch (e) { err.textContent = e.message; saveBtn.disabled = false; }
      });
      out.append(h('div', { class: 'card' }, h('h2', { class: 'first' }, 'Zeitplan und Aufbewahrung'),
        h('div', { class: 'form-grid' },
          h('div', { class: 'field full' }, h('label', { class: 'check' }, enabled, h('strong', null, 'Diese Schule automatisch sichern')),
            h('div', { class: 'hint' }, 'Unabhängig von der Gesamtsicherung des Schulträgers. Ein verpasster Zeitpunkt wird beim nächsten Start nachgeholt.')),
          field('Intervall', modeSel), h('div'), hoursF, timeF, dayF,
          field('Aufbewahrung: Anzahl Revisionen', keepIn, 'Leer = Voreinstellung des Schulträgers (' + d.defaults.keepCount + ').'),
          field('Aufbewahrung: höchstens … Tage', keepDaysIn, 'Leer = Voreinstellung (' + (d.defaults.keepDays || 'nur nach Anzahl') + '); 0 = nur nach Anzahl. Die neueste Revision bleibt immer.')),
        h('h3', null, 'Inhalt'), h('div', { class: 'bk-contents' }, contentRows),
        h('div', { class: 'toolbar toolbar-top' }, saveBtn), err));
      syncMode();

      // ---- Verlauf
      out.append(h('h2', null, 'Verlauf'));
      if (!d.runs.length) out.append(h('div', { class: 'card' }, emptyBox('Noch keine Sicherung oder Wiederherstellung.')));
      else out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data compact' },
        h('thead', null, h('tr', null, h('th', null, 'Beginn'), h('th', null, 'Art'), h('th', null, 'Ergebnis'), h('th', null, 'Hinweis'))),
        h('tbody', null, d.runs.map((r) => h('tr', null,
          h('td', null, fmtDateTime(r.startedAt)),
          h('td', null, bkRunKind(r)),
          h('td', null, r.status === 'ok' ? badge('erfolgreich', 'ok') : r.status === 'running' ? badge('läuft', 'warn') : badge('fehlgeschlagen', 'bad')),
          h('td', null, r.message || '', r.description ? h('div', { class: 'hint' }, r.description) : null)))))));
      out.append(h('div', { class: 'card' }, h('h2', { class: 'first' }, 'Hinweise'),
        h('ul', { class: 'plain' },
          h('li', null, 'Eine Revision enthält personenbezogene Daten dieser Schule. Heruntergeladene Dateien bitte sicher aufbewahren und nicht weitergeben.'),
          h('li', null, 'Beim Zurückspielen werden Benutzer und lokale Konten nur ergänzt bzw. aktualisiert, nie gelöscht; Kennwörter vorhandener Konten bleiben, wie sie sind. Das Protokoll wird nur ergänzt.'),
          h('li', null, 'Inzwischen an eine andere Schule umgesetzte Medien bleiben dort; sie werden übersprungen und in der Vorschau genannt.'))));
    }
    await load();
  }

  // ------------------------------------------------------------------ Rechte & Benutzergruppen (Bibliotheksadmins, Schulträger)
  // Rechte gelten je Schule. Die Schulträger-Administration legt Bibliotheksadmins fest; diese vergeben Rechte an Personen,
  // Benutzergruppen, „alle Lehrkräfte“ und (im AD-Betrieb) AD-Gruppen. Änderungen wirken sofort.
  const PERM_IMPLIES = { 'items.edit': ['items.view'], 'categories.manage': ['items.view'], 'groups.manage': ['items.view'], 'loans.manage': ['items.view'], 'bookings.manage': ['bookings.create'] };
  const SUBJECT_TYPE = { user: 'Person', group: 'Benutzergruppe', role: 'Rolle', adgroup: 'AD-Gruppe' };
  const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
  const normDn = (s) => String(s || '').trim().toLowerCase().replace(/\s*,\s*/g, ',');

  // ------------------------------------------------------------------ Verzeichnis-Browser (Active Directory)
  // Überall, wo ein Distinguished Name (OU, Sicherheitsgruppe) oder ein Konto gewählt wird, öffnet „Durchsuchen …“ dieses Fenster.
  // Schulträger sehen das ganze Verzeichnis, Bibliotheksadmins nur den Bereich ihrer Schule (der Server begrenzt, lib/DirBrowse.ps1).
  // Das Eintippen des Pfades bleibt immer möglich; der Browser trägt nur den gewählten Wert ein.
  const DIR_PICK = {
    ou: { title: 'OU auswählen', hint: 'Klicken Sie auf eine OU, um hineinzugehen. „Diese OU übernehmen“ wählt die OU, in der Sie gerade sind; „Auswählen“ wählt eine OU der Liste.', ok: 'Diese OU übernehmen', search: 'OU suchen' },
    group: { title: 'Sicherheitsgruppe auswählen', hint: 'Klicken Sie auf eine OU, um hineinzugehen, und wählen Sie die Gruppe mit „Auswählen“. Angezeigt werden nur Sicherheitsgruppen.', ok: '', search: 'Gruppe suchen' },
    user: { title: 'Konto auswählen', hint: 'Klicken Sie auf eine OU, um hineinzugehen, und wählen Sie das Konto mit „Auswählen“. Angezeigt werden nur aktive Konten.', ok: '', search: 'Konto suchen' },
  };
  const DIR_ICON = { ou: '📁', container: '🗂️', group: '👥', user: '👤' };
  const dirPath = (params) => (isAdmin() ? '/api/admin/directory?' : '/api/perms/directory?') + qs(params);
  // Eltern-DN (maskierte Kommas „\,“ gehören zum Namen)
  function dnParent(dn) {
    const t = String(dn || '');
    let esc = false;
    for (let i = 0; i < t.length; i += 1) {
      const c = t[i];
      if (esc) { esc = false; continue; }
      if (c === '\\') { esc = true; continue; }
      if (c === ',') return t.slice(i + 1).trim();
    }
    return '';
  }

  // pick: 'ou' | 'group' | 'user'; start: DN des Containers, in dem begonnen wird (nicht erreichbar -> Wurzel); onPick(eintrag) mit { dn, name, sam, kind }
  function dirBrowse({ pick, start, onPick }) {
    const T = DIR_PICK[pick];
    const st = { dn: '', q: '', seq: 0, data: null };
    const banner = h('div');
    const crumbs = h('nav', { class: 'dir-crumbs', 'aria-label': 'Pfad im Verzeichnis' });
    const current = h('div', { class: 'dir-current mono' });
    const list = h('div', { class: 'dir-list', role: 'list', 'aria-live': 'polite' });
    const note = h('p', { class: 'hint' });
    const qIn = h('input', {
      type: 'search', autocomplete: 'off', spellcheck: 'false', 'aria-label': T.search, placeholder: T.search + ' (ab 2 Zeichen) …',
      oninput: debounce(() => { st.q = qIn.value.trim(); load(st.dn); }, 300),
      onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); st.q = qIn.value.trim(); load(st.dn); } },
    });
    let m;

    const nav = (dn) => { st.q = ''; qIn.value = ''; load(dn); };
    async function choose(it) {
      try { await onPick({ dn: it.dn, name: it.name, sam: it.sam, kind: it.kind }); m.close(); } catch (e) { m.setError(e.message); }
    }
    function drawCrumbs(d) {
      clear(crumbs);
      const parts = [];
      if (d.multiRoot) parts.push(d.current ? h('button', { type: 'button', onclick: () => nav('') }, 'Bereiche') : h('span', { class: 'cur' }, 'Bereiche'));
      d.path.forEach((c, i) => parts.push(i === d.path.length - 1 ? h('span', { class: 'cur', 'aria-current': 'location' }, c.name) : h('button', { type: 'button', title: c.dn, onclick: () => nav(c.dn) }, c.name)));
      parts.forEach((p, i) => { if (i) crumbs.append(h('span', { class: 'sep', 'aria-hidden': 'true' }, '›')); crumbs.append(p); });
    }
    function drawRow(it) {
      return h('div', { class: 'dir-row', role: 'listitem' },
        h('span', { class: 'ic', 'aria-hidden': 'true' }, DIR_ICON[it.kind] || '📄'),
        h('span', { class: 'dir-main' },
          it.open ? h('button', { class: 'dir-open', type: 'button', onclick: () => nav(it.dn) }, it.name) : h('strong', { class: 'dir-name' }, it.name),
          (it.detail || it.where) ? h('small', null, joinNice([it.detail, it.where ? 'in ' + it.where : ''])) : null),
        it.selectable ? h('button', { class: 'btn small primary dir-pick', type: 'button', 'aria-label': it.name + ' auswählen', onclick: () => choose(it) }, 'Auswählen') : null);
    }
    function draw(d) {
      st.data = d;
      list.removeAttribute('aria-busy');
      clear(banner);
      drawCrumbs(d);
      current.textContent = d.current ? d.current.dn : 'Bitte einen Bereich öffnen.';
      qIn.placeholder = T.search + ' (ab 2 Zeichen) …';
      qIn.setAttribute('aria-label', d.current ? T.search + ' in „' + d.current.name + '“' : T.search);
      clear(list);
      if (!d.items.length) list.append(h('div', { class: 'empty' }, d.searching ? 'Keine Treffer.' : (pick === 'ou' ? 'Hier gibt es keine weiteren OUs.' : 'Hier gibt es nichts zum Auswählen.')));
      else d.items.forEach((it) => list.append(drawRow(it)));
      note.textContent = d.more ? `Es werden nur die ersten ${d.max} Einträge angezeigt. Bitte die Suche nutzen, um gezielt zu suchen.` : (d.searching ? 'Suchergebnisse. Zum Durchblättern das Suchfeld leeren.' : '');
    }
    async function load(dn, fallback) {
      const my = ++st.seq;
      list.setAttribute('aria-busy', 'true');
      try {
        const d = await api('GET', dirPath({ pick, dn, q: st.q.length >= 2 ? st.q : '' }));
        if (my !== st.seq) return;
        st.dn = d.current ? d.current.dn : '';
        draw(d);
      } catch (e) {
        if (my !== st.seq) return;
        if (fallback && dn && (e.status === 403 || e.status === 404)) { load('', false); return; }
        list.removeAttribute('aria-busy');
        clear(list); clear(crumbs); current.textContent = '';
        list.append(h('div', { class: 'dir-error' },
          h('p', { class: 'form-error' }, e.message),
          h('p', { class: 'hint' }, 'Sie können den Pfad auch von Hand in das Eingabefeld eintragen.'),
          h('button', { class: 'btn small', type: 'button', onclick: () => load(st.dn) }, 'Erneut versuchen')));
      }
    }
    const actions = [{ label: 'Abbrechen', onClick: (x) => x.close() }];
    if (T.ok) {
      actions.push({
        label: T.ok, kind: 'primary', onClick: async () => {
          const c = st.data && st.data.current;
          if (!c) throw new Error('Bitte öffnen Sie zuerst einen Bereich.');
          await choose({ dn: c.dn, name: c.name, sam: '', kind: 'ou' });
        },
      });
    }
    m = modal({
      title: T.title, wide: true, actions,
      body: h('div', { class: 'dir-browser' }, banner, h('p', { class: 'hint' }, T.hint), crumbs, current, qIn, list, note),
    });
    load(start || '', true);
    qIn.focus();
  }

  // Eingabefeld für einen DN mit Schaltfläche „Durchsuchen …“ (pick: 'ou' | 'group')
  function dnRow(input, pick, label) {
    const btn = h('button', {
      class: 'btn', type: 'button', 'aria-label': (label || 'Pfad') + ' im Verzeichnis durchsuchen',
      onclick: () => dirBrowse({ pick, start: dnParent(input.value), onPick: (it) => { input.value = it.dn; input.dispatchEvent(new Event('input', { bubbles: true })); input.focus(); } }),
    }, 'Durchsuchen …');
    return h('div', { class: 'dn-row' }, input, btn);
  }
  function dnField(label, input, hint, pick, cls) {
    const f = field(label, input, hint, cls);
    const row = dnRow(input, pick, label);
    f.querySelector('label').after(row);
    return f;
  }

  // Personensuche innerhalb der Schule; multiple = mehrere Personen sammeln
  function peoplePicker(P, multiple, onPick) {
    const chosen = new Map();
    const chips = h('div', { class: 'chips' });
    const search = h('input', { type: 'search', placeholder: 'Name oder Konto suchen (mind. 2 Zeichen) …', autocomplete: 'off', 'aria-label': 'Person suchen' });
    const list = h('div', { class: 'results', hidden: true });
    function drawChips() {
      clear(chips);
      chosen.forEach((u, sam) => chips.append(h('span', { class: 'chip' }, u.displayName, ' ',
        h('button', { class: 'btn ghost small', type: 'button', 'aria-label': u.displayName + ' entfernen', onclick: () => { chosen.delete(sam); drawChips(); } }, '×'))));
    }
    search.addEventListener('input', debounce(async () => {
      const q = search.value.trim();
      if (q.length < 2) { list.hidden = true; return; }
      try {
        const d = await api('GET', P('/api/perms/users', { q }));
        clear(list);
        if (!d.users.length) list.append(h('div', { class: 'empty' }, 'Keine Person gefunden.'));
        d.users.forEach((u) => list.append(h('button', { type: 'button', onclick: () => {
          if (onPick) { onPick(u); search.value = ''; list.hidden = true; return; } // Aufrufer verwaltet die Auswahl selbst
          if (!multiple) chosen.clear();
          chosen.set(u.sam, u); search.value = ''; list.hidden = true; drawChips();
        } }, h('strong', null, u.displayName), ' ', h('small', null, u.sam + (u.isTeacher ? ' · Lehrkraft' : '')))));
        list.hidden = false;
      } catch (e) { toast(e.message, true); }
    }, 250));
    return { node: h('div', null, chips, search, list), get: () => [...chosen.values()] };
  }

  // Rechte einer Person, Benutzergruppe, Rolle oder AD-Gruppe bearbeiten
  function rightsDialog(ctx, subj, onSaved) {
    const hasAdmin = subj.permissions.includes(ctx.adminKey);
    const adminType = subj.subjectType === 'user' || subj.subjectType === 'adgroup';
    const locked = hasAdmin && !ctx.canGrantAdmin; // Bibliotheksadmins ändert nur die Schulträger-Administration
    const explicit = new Set(subj.permissions.filter((k) => k !== ctx.adminKey));
    [...explicit].forEach((k) => (PERM_IMPLIES[k] || []).forEach((i) => explicit.delete(i)));
    let adminSel = hasAdmin;
    const uid = ++state.seq;
    const list = h('div', { class: 'rights' });
    const labelOf = (k) => (ctx.catalog.find((p) => p.key === k) || {}).label || k;
    function draw(focusId) {
      clear(list);
      const via = new Map();
      explicit.forEach((k) => (PERM_IMPLIES[k] || []).forEach((i) => { if (!via.has(i)) via.set(i, k); }));
      ctx.catalog.forEach((p, idx) => {
        const id = `rt${uid}-${idx}`;
        const viaOnly = via.has(p.key) && !explicit.has(p.key);
        list.append(h('div', { class: 'right' },
          h('input', { id, type: 'checkbox', checked: adminSel || explicit.has(p.key) || viaOnly, disabled: locked || adminSel || viaOnly,
            onchange: (e) => { if (e.target.checked) { explicit.add(p.key); (PERM_IMPLIES[p.key] || []).forEach((i) => explicit.delete(i)); } else explicit.delete(p.key); draw(id); } }),
          h('label', { for: id }, h('strong', null, p.label), h('small', { class: 'sub' }, adminSel ? 'durch „Bibliotheksadmin“ enthalten' : viaOnly ? `enthalten in „${labelOf(via.get(p.key))}“` : p.help))));
      });
      if (focusId) { const el = document.getElementById(focusId); if (el) el.focus(); }
    }
    draw();
    const adminBlock = (ctx.canGrantAdmin && adminType) || hasAdmin
      ? h('div', { class: 'field full admin-block' },
        h('label', { class: 'check' }, h('input', { type: 'checkbox', checked: adminSel, disabled: !ctx.canGrantAdmin || !adminType, onchange: (e) => { adminSel = e.target.checked; draw(); } }), 'Bibliotheksadmin dieser Schule'),
        h('div', { class: 'hint' }, ctx.canGrantAdmin ? 'Hat alle Rechte in dieser Schule und verwaltet Rechte und Benutzergruppen. Dies kann nur eine Person oder eine AD-Gruppe sein.' : 'Bibliotheksadmins legt nur die Schulträger-Administration fest.'))
      : null;
    const scopeHint = { role: 'Gilt für alle Lehrkräfte dieser Schule.', group: 'Gilt für alle Mitglieder der Benutzergruppe.', adgroup: 'Gilt für alle Mitglieder der AD-Gruppe (nach der nächsten Anmeldung bzw. dem nächsten Abgleich).', user: '' }[subj.subjectType];
    const actions = [{ label: locked ? 'Schließen' : 'Abbrechen', onClick: (x) => x.close() }];
    if (!locked) {
      if (subj.permissions.length) {
        actions.push({ label: 'Alle Rechte entziehen', kind: 'danger', onClick: async (x) => {
          if (!(await confirmBox('Rechte entziehen', `Alle Rechte von „${subj.label}“ in dieser Schule entziehen?`, 'Entziehen', true))) return;
          await api('PUT', ctx.P('/api/perms/subject'), { subjectType: subj.subjectType, subjectKey: subj.subjectKey, permissions: [] });
          toast('Rechte entzogen.'); x.close(); onSaved();
        } });
      }
      actions.push({ label: 'Speichern', kind: 'primary', onClick: async (x) => {
        await api('PUT', ctx.P('/api/perms/subject'), { subjectType: subj.subjectType, subjectKey: subj.subjectKey, permissions: adminSel ? [ctx.adminKey] : [...explicit] });
        toast('Rechte gespeichert.'); x.close(); onSaved();
      } });
    }
    modal({
      title: `Rechte: ${subj.label}`, wide: true,
      body: h('div', { class: 'form-grid' },
        h('p', { class: 'muted full' }, [`${SUBJECT_TYPE[subj.subjectType] || ''} in ${ctx.tenantName}.`, scopeHint, 'Änderungen gelten sofort.'].filter(Boolean).join(' ')),
        locked ? h('p', { class: 'form-error full' }, 'Dies ist ein Bibliotheksadmin. Seine Rechte kann nur die Schulträger-Administration ändern.') : null,
        adminBlock, h('div', { class: 'field full' }, list)),
      actions,
    });
  }

  // Auswahl, wem Rechte vergeben werden
  async function grantDialog(ctx, subjects, onNext) {
    let type = 'user';
    const groups = (await api('GET', ctx.P('/api/perms/groups'))).groups;
    const opts = [['user', 'Einzelne Person'], ['group', 'Benutzergruppe'], ['role', 'Alle Lehrkräfte']];
    if (ctx.adMode) opts.push(['adgroup', 'AD-Gruppe']);
    const picker = peoplePicker(ctx.P, false);
    const groupSel = select([['', '— Benutzergruppe wählen —'], ...groups.map((g) => [String(g.id), g.name])], '', null, { 'aria-label': 'Benutzergruppe' });
    const dnIn = h('input', { type: 'text', maxlength: '400', placeholder: 'CN=SAM-Verwaltung,OU=Gruppen,DC=schule,DC=local', 'aria-label': 'AD-Gruppe (Distinguished Name)' });
    const slot = h('div');
    const typeSel = select(opts, type, (v) => { type = v; draw(); }, { 'aria-label': 'Berechtigte' });
    function draw() {
      clear(slot);
      if (type === 'user') slot.append(picker.node);
      else if (type === 'group') slot.append(groupSel, groups.length ? null : h('p', { class: 'hint' }, 'Es gibt noch keine Benutzergruppen. Legen Sie sie im Reiter „Benutzergruppen“ an.'));
      else if (type === 'role') slot.append(h('p', { class: 'muted' }, 'Die Rechte gelten für alle Lehrkräfte dieser Schule.'));
      else slot.append(dnRow(dnIn, 'group', 'AD-Gruppe'), h('p', { class: 'hint' }, 'Distinguished Name der AD-Gruppe – eintragen oder über „Durchsuchen …“ auswählen. Mitglieder erhalten die Rechte nach der nächsten Anmeldung bzw. dem nächsten Abgleich.'));
    }
    draw();
    modal({
      title: 'Rechte vergeben an …',
      body: h('div', { class: 'form-grid' }, field('Berechtigte', typeSel, null, 'full'), h('div', { class: 'full' }, slot)),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Weiter', kind: 'primary', onClick: async (x) => {
          let subj;
          if (type === 'user') {
            const u = picker.get()[0];
            if (!u) throw new Error('Bitte eine Person auswählen.');
            subj = { subjectType: 'user', subjectKey: u.sam, label: u.displayName };
          } else if (type === 'group') {
            if (!groupSel.value) throw new Error('Bitte eine Benutzergruppe auswählen.');
            subj = { subjectType: 'group', subjectKey: groupSel.value, label: (groups.find((g) => String(g.id) === groupSel.value) || {}).name || 'Benutzergruppe' };
          } else if (type === 'role') {
            subj = { subjectType: 'role', subjectKey: 'teacher', label: 'Alle Lehrkräfte' };
          } else {
            if (!dnIn.value.trim()) throw new Error('Bitte den Distinguished Name der AD-Gruppe eingeben.');
            subj = { subjectType: 'adgroup', subjectKey: normDn(dnIn.value), label: 'AD: ' + dnIn.value.trim() };
          }
          const ex = subjects.find((s) => s.subjectType === subj.subjectType && (s.subjectType === 'adgroup' ? normDn(s.subjectKey) === subj.subjectKey : s.subjectKey === subj.subjectKey));
          subj.permissions = ex ? ex.permissions : [];
          if (ex) subj.label = ex.label;
          x.close(); onNext(subj);
        },
      }],
    });
  }

  // Bibliotheksadmin ernennen (nur Schulträger-Administration)
  function adminDialog(ctx, onDone) {
    let type = 'user';
    const picker = peoplePicker(ctx.P, false);
    const dnIn = h('input', { type: 'text', maxlength: '400', placeholder: 'CN=SAM-Admins,OU=Gruppen,DC=schule,DC=local', 'aria-label': 'AD-Gruppe (Distinguished Name)' });
    const slot = h('div');
    const opts = [['user', 'Einzelne Person']];
    if (ctx.adMode) opts.push(['adgroup', 'AD-Gruppe']);
    const typeSel = select(opts, type, (v) => { type = v; draw(); }, { 'aria-label': 'Bibliotheksadmin' });
    const dnBox = dnRow(dnIn, 'group', 'AD-Gruppe');
    function draw() { clear(slot); slot.append(type === 'user' ? picker.node : dnBox); }
    draw();
    modal({
      title: `Bibliotheksadmin für ${ctx.tenantName}`,
      body: h('div', { class: 'form-grid' },
        h('p', { class: 'muted full' }, 'Bibliotheksadmins haben alle Rechte in dieser Schule und vergeben Rechte an andere Personen und Benutzergruppen der Schule.'),
        field('Wer', typeSel, null, 'full'), h('div', { class: 'full' }, slot)),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Zum Bibliotheksadmin machen', kind: 'primary', onClick: async (x) => {
          let key;
          if (type === 'user') { const u = picker.get()[0]; if (!u) throw new Error('Bitte eine Person auswählen.'); key = u.sam; } else { if (!dnIn.value.trim()) throw new Error('Bitte den Distinguished Name der AD-Gruppe eingeben.'); key = normDn(dnIn.value); }
          await api('PUT', ctx.P('/api/perms/subject'), { subjectType: type, subjectKey: key, permissions: [ctx.adminKey] });
          toast('Bibliotheksadmin gespeichert.'); x.close(); onDone();
        },
      }],
    });
  }

  // Benutzergruppe: Name, Beschreibung und Mitglieder
  async function permGroupDialog(ctx, id, onChanged) {
    const g = await api('GET', ctx.P('/api/perms/groups/' + id));
    const nameIn = h('input', { type: 'text', maxlength: '80', value: g.name });
    const descIn = h('textarea', { maxlength: '300', value: g.description || '' });
    const sel = new Set();
    const picker = peoplePicker(ctx.P, true);
    const count = h('span', { class: 'muted' });
    const upd = () => { count.textContent = plural(g.members.length, 'Mitglied', 'Mitglieder') + (sel.size ? `, ${sel.size} ausgewählt` : ''); };
    const rows = g.members.map((m) => {
      const mid = 'pgm' + (++state.seq);
      return h('div', { class: 'pick' },
        h('input', { id: mid, type: 'checkbox', 'aria-label': m.displayName, onchange: (e) => { if (e.target.checked) sel.add(m.sam); else sel.delete(m.sam); upd(); } }),
        h('label', { class: 'pick-main', for: mid }, h('strong', null, m.displayName), h('small', { class: 'sub' }, joinNice([m.sam, m.isTeacher ? 'Lehrkraft' : '', m.enabled ? '' : 'deaktiviert']))));
    });
    upd();
    const reopen = (x) => { x.close(); onChanged(); permGroupDialog(ctx, id, onChanged).catch((e) => toast(e.message, true)); };
    modal({
      title: `Benutzergruppe: ${g.name}`, wide: true,
      body: h('div', { class: 'form-grid' },
        field('Name', nameIn), field('Beschreibung', descIn, null, 'full'),
        h('div', { class: 'field full' }, h('label', null, 'Mitglieder'), h('div', { class: 'toolbar' }, count),
          g.members.length ? h('div', { class: 'picklist', role: 'group', 'aria-label': 'Mitglieder' }, rows) : emptyBox('Die Gruppe hat noch keine Mitglieder.')),
        h('div', { class: 'field full' }, h('label', null, 'Personen hinzufügen'), picker.node)),
      actions: [
        { label: 'Schließen', onClick: (x) => x.close() },
        { label: 'Rechte der Gruppe …', onClick: async (x) => {
          x.close();
          const o = await api('GET', ctx.P('/api/perms/overview'));
          const ex = o.subjects.find((s) => s.subjectType === 'group' && s.subjectKey === String(g.id));
          rightsDialog(ctx, { subjectType: 'group', subjectKey: String(g.id), label: g.name, permissions: ex ? ex.permissions : [] }, onChanged);
        } },
        { label: 'Ausgewählte entfernen', onClick: async (x) => {
          if (!sel.size) throw new Error('Bitte zuerst Mitglieder in der Liste auswählen.');
          const r = await api('POST', ctx.P(`/api/perms/groups/${g.id}/members/remove`), { sams: [...sel] });
          toast(`${plural(r.removed, 'Mitglied', 'Mitglieder')} entfernt.`); reopen(x);
        } },
        { label: 'Hinzufügen', onClick: async (x) => {
          const add_ = picker.get();
          if (!add_.length) throw new Error('Bitte zuerst Personen suchen und auswählen.');
          const r = await api('POST', ctx.P(`/api/perms/groups/${g.id}/members`), { sams: add_.map((u) => u.sam) });
          toast(`${plural(r.added, 'Person', 'Personen')} hinzugefügt.`); reopen(x);
        } },
        { label: 'Speichern', kind: 'primary', onClick: async (x) => {
          await api('PUT', ctx.P('/api/perms/groups/' + g.id), { name: nameIn.value, description: descIn.value });
          toast('Gespeichert.'); x.close(); onChanged();
        } },
      ],
    });
  }

  async function viewPerms(box) {
    const tenant = isAdmin() ? writeTenant() : state.me.tenantId;
    box.append(h('h1', null, 'Rechte & Benutzergruppen'));
    if (!tenant) { box.append(h('div', { class: 'card' }, emptyBox('Bitte wählen Sie oben zuerst eine Schule aus.'))); return; }
    const P = (path, extra) => { const q = qs(Object.assign({ tenant: isAdmin() ? tenant : '' }, extra || {})); return q ? path + '?' + q : path; };
    const cat = await api('GET', P('/api/perms/catalog'));
    const ctx = { P, catalog: cat.permissions, adminKey: cat.adminKey, canGrantAdmin: isAdmin(), adMode: false, tenantName: '' };
    const labels = new Map(ctx.catalog.map((p) => [p.key, p.label]));
    labels.set(ctx.adminKey, 'Bibliotheksadmin');
    const rightBadges = (perms) => (perms.length ? h('div', { class: 'badges' }, perms.map((k) => badge(labels.get(k) || k, k === ctx.adminKey ? 'ok' : ''))) : h('span', { class: 'muted' }, 'keine Rechte'));
    const st = { tab: 'subjects' };
    const tabs = h('div', { class: 'tabs', role: 'tablist' });
    const out = h('div');
    box.append(h('p', { class: 'muted' }, 'Legen Sie fest, wer in dieser Schule was in S.A.M. tun darf. Rechte gelten nur für die jeweilige Schule und sofort. Alle angemeldeten Personen dürfen weiterhin stöbern und ihre eigenen Ausleihen sehen.'), tabs, out);

    function drawTabs() {
      clear(tabs);
      [['subjects', 'Berechtigte'], ['groups', 'Benutzergruppen'], ['effective', 'Wer darf was?']].forEach(([id, text]) =>
        tabs.append(h('button', { type: 'button', role: 'tab', 'aria-selected': st.tab === id ? 'true' : 'false', onclick: () => { st.tab = id; render(); } }, text)));
    }

    async function renderSubjects() {
      const d = await api('GET', P('/api/perms/overview'));
      ctx.canGrantAdmin = d.canGrantAdmin; ctx.adMode = d.adMode; ctx.tenantName = d.tenantName;
      const admins = d.subjects.filter((s) => s.permissions.includes(ctx.adminKey));
      const others = d.subjects.filter((s) => !s.permissions.includes(ctx.adminKey));
      const open = (s) => rightsDialog(ctx, s, render);
      out.append(h('h2', null, `Bibliotheksadmins – ${d.tenantName}`),
        h('p', { class: 'muted' }, 'Bibliotheksadmins haben alle Rechte in dieser Schule und vergeben Rechte an Personen und Benutzergruppen. Ernannt werden sie von der Schulträger-Administration.'));
      if (ctx.canGrantAdmin) out.append(h('div', { class: 'toolbar' }, h('button', { class: 'btn primary', type: 'button', onclick: () => adminDialog(ctx, render) }, '+ Bibliotheksadmin ernennen')));
      if (!admins.length) out.append(h('div', { class: 'card' }, emptyBox('Für diese Schule ist noch kein Bibliotheksadmin festgelegt.')));
      else out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, 'Wer'), h('th', null, 'Art'), h('th', null, ''))),
        h('tbody', null, admins.map((s) => h('tr', null, h('td', null, h('strong', null, s.label)), h('td', null, SUBJECT_TYPE[s.subjectType] || s.subjectType),
          h('td', { class: 'actions' }, ctx.canGrantAdmin ? h('button', { class: 'btn small', type: 'button', onclick: () => open(s) }, 'Ändern …') : null)))))));
      out.append(h('h2', null, 'Rechte'),
        h('div', { class: 'toolbar' }, h('button', { class: 'btn primary', type: 'button', onclick: () => grantDialog(ctx, d.subjects, (subj) => rightsDialog(ctx, subj, render)).catch((e) => toast(e.message, true)) }, '+ Rechte vergeben …')));
      if (!others.length) out.append(h('div', { class: 'card' }, emptyBox('Es sind noch keine Rechte vergeben.')));
      else out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, 'Wer'), h('th', null, 'Art'), h('th', null, 'Rechte'), h('th', null, ''))),
        h('tbody', null, others.map((s) => h('tr', null, h('td', null, h('strong', null, s.label)), h('td', null, SUBJECT_TYPE[s.subjectType] || s.subjectType), h('td', null, rightBadges(s.permissions)),
          h('td', { class: 'actions' }, h('button', { class: 'btn small', type: 'button', onclick: () => open(s) }, 'Ändern …'))))))));
    }

    async function renderGroups() {
      const d = await api('GET', P('/api/perms/groups'));
      const o = await api('GET', P('/api/perms/overview'));
      ctx.canGrantAdmin = o.canGrantAdmin; ctx.adMode = o.adMode; ctx.tenantName = o.tenantName;
      out.append(h('h2', null, 'Benutzergruppen'),
        h('p', { class: 'muted' }, 'Mit Benutzergruppen vergeben Sie Rechte für mehrere Personen auf einmal, z. B. „Medienwart“ oder „Fachschaft Deutsch“. Die Gruppen gelten nur in dieser Schule.'),
        h('div', { class: 'toolbar' }, h('button', { class: 'btn primary', type: 'button', onclick: () => newGroupDialog() }, '+ Neue Benutzergruppe')));
      if (!d.groups.length) { out.append(h('div', { class: 'card' }, emptyBox('Es gibt noch keine Benutzergruppen.'))); return; }
      out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, 'Gruppe'), h('th', null, 'Mitglieder'), h('th', null, 'Rechte'), h('th', null, ''))),
        h('tbody', null, d.groups.map((g) => {
          const ex = o.subjects.find((s) => s.subjectType === 'group' && s.subjectKey === String(g.id));
          return h('tr', null,
            h('td', null, h('strong', null, g.name), g.description ? h('span', { class: 'sub' }, g.description) : null),
            h('td', null, String(g.memberCount)), h('td', null, rightBadges(ex ? ex.permissions : [])),
            h('td', { class: 'actions' },
              h('button', { class: 'btn small', type: 'button', onclick: () => permGroupDialog(ctx, g.id, render).catch((e) => toast(e.message, true)) }, 'Mitglieder …'), ' ',
              h('button', { class: 'btn small', type: 'button', onclick: () => rightsDialog(ctx, { subjectType: 'group', subjectKey: String(g.id), label: g.name, permissions: ex ? ex.permissions : [] }, render) }, 'Rechte …'), ' ',
              h('button', { class: 'btn small', type: 'button', onclick: async () => {
                if (!(await confirmBox('Benutzergruppe löschen', `Benutzergruppe „${g.name}“ löschen? Ihre Rechte entfallen damit.`, 'Löschen', true))) return;
                try { await api('DELETE', P('/api/perms/groups/' + g.id), {}); toast('Benutzergruppe gelöscht.'); render(); } catch (e) { toast(e.message, true); }
              } }, 'Löschen')));
        })))));
    }
    function newGroupDialog() {
      const nameIn = h('input', { type: 'text', maxlength: '80', placeholder: 'z. B. Medienwart' });
      const descIn = h('textarea', { maxlength: '300', placeholder: 'optional' });
      modal({
        title: 'Neue Benutzergruppe',
        body: h('div', { class: 'form-grid' }, field('Name', nameIn, null, 'full'), field('Beschreibung', descIn, null, 'full')),
        actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
          label: 'Anlegen', kind: 'primary', onClick: async (x) => {
            const r = await api('POST', P('/api/perms/groups'), { name: nameIn.value, description: descIn.value });
            toast('Benutzergruppe angelegt.'); x.close(); await render(); permGroupDialog(ctx, r.id, render).catch((e) => toast(e.message, true));
          },
        }],
      });
      nameIn.focus();
    }

    async function renderEffective() {
      const picker = peoplePicker(P, false);
      const res = h('div');
      const go = h('button', { class: 'btn primary', type: 'button', onclick: async () => {
        const u = picker.get()[0];
        if (!u) { toast('Bitte zuerst eine Person auswählen.', true); return; }
        clear(res);
        try {
          const d = await api('GET', P('/api/perms/effective', { sam: u.sam }));
          res.append(h('h3', null, `${d.name} (${d.sam})`),
            d.permissions.length
              ? h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
                h('thead', null, h('tr', null, h('th', null, 'Recht'), h('th', null, 'Woher'))),
                h('tbody', null, d.permissions.map((p) => h('tr', null, h('td', null, h('strong', null, labels.get(p.permission) || p.permission)), h('td', null, p.from.join('; ')))))))
              : h('div', { class: 'card' }, emptyBox('Diese Person hat keine besonderen Rechte: Sie darf stöbern und ihre eigenen Ausleihen sehen.')));
        } catch (e) { res.append(errorBox(e)); }
      } }, 'Rechte anzeigen');
      out.append(h('h2', null, 'Wer darf was?'), h('p', { class: 'muted' }, 'Zeigt die wirksamen Rechte einer Person und woher sie stammen (persönlich, als Lehrkraft, über eine Benutzergruppe oder AD-Gruppe).'),
        h('div', { class: 'form-grid' }, h('div', { class: 'full permpick' }, picker.node)), h('div', { class: 'toolbar' }, go), res);
    }

    async function render() {
      drawTabs(); clear(out);
      try {
        if (st.tab === 'subjects') await renderSubjects(); else if (st.tab === 'groups') await renderGroups(); else await renderEffective();
      } catch (e) { clear(out); out.append(errorBox(e)); }
    }
    await render();
  }

  // ------------------------------------------------------------------ Inventarnummern (Muster, Schulträger)
  async function viewPatterns(box) {
    const d = await api('GET', '/api/inventory/patterns');
    const inputs = new Map();
    const prevs = new Map();
    const code = (t) => h('code', null, t);
    const body = h('tbody');
    async function preview(p) {
      const out = prevs.get(p.itemType);
      const url = `/api/inventory/preview?type=${encodeURIComponent(p.itemType)}&year=${d.year}&pattern=${encodeURIComponent(inputs.get(p.itemType).value)}`;
      try {
        const r = await api('GET', url);
        clear(out);
        if (!r.ok) { out.append(h('span', { class: 'form-error' }, r.error || 'Ungültiges Muster.')); return; }
        out.append(h('span', { class: 'mono' }, r.numbers[0]), h('span', { class: 'sub' }, r.legacy ? 'fortlaufend ohne Muster (wie bisher)' : `nächste freie Nummer für ${d.year}`));
      } catch (e) { clear(out); out.append(h('span', { class: 'form-error' }, e.message)); }
    }
    d.patterns.forEach((p) => {
      const inp = h('input', { type: 'text', class: 'mono', maxlength: '60', value: p.pattern || '', placeholder: 'leer = ' + d.legacyPrefix + '…', autocapitalize: 'characters', autocomplete: 'off', spellcheck: 'false', 'aria-label': 'Muster für ' + p.label, oninput: debounce(() => preview(p), 300) });
      const out = h('div', { 'aria-live': 'polite' });
      inputs.set(p.itemType, inp); prevs.set(p.itemType, out);
      body.append(h('tr', null, h('td', null, h('strong', null, p.label)), h('td', null, inp), h('td', null, out)));
      preview(p);
    });
    box.append(h('h1', null, 'Inventarnummern'),
      h('div', { class: 'card' },
        h('p', null, 'Inventarnummern werden je Grundart nach einem Muster vergeben und sind für alle Schulen eindeutig. Das Anschaffungsjahr des Mediums geht in die Nummer ein.'),
        h('ul', { class: 'plainlist' },
          h('li', null, code('{YY}'), ' zweistelliges Anschaffungsjahr (2024 → 24), ', code('{YYYY}'), ' vierstellig'),
          h('li', null, code('{NNNN}'), ' laufende Nummer am Ende. Die Anzahl der N ist die Mindestzahl der Stellen (0001, 0002 …). Der Zähler läuft je Präfix: TA24- und TA25- zählen getrennt.'),
          h('li', null, 'Feste Zeichen: Buchstaben A–Z, Ziffern, Punkt und Minus.'),
          h('li', null, 'Beispiele: ', code('TA{YY}-{NNNN}'), ' → TA24-0001 (Tablet, angeschafft 2024), ', code('BU{YY}-{NNNN}'), ' → BU10-0001 (Buch, angeschafft 2010), ', code('BU{YYYY}.{NNN}'), ' → BU2010.001'),
          h('li', null, 'Ein leeres Muster vergibt fortlaufende Nummern wie bisher (', code(d.legacyPrefix + '…'), ').'),
          h('li', null, 'Eine Änderung gilt nur für neu angelegte Medien. Vorhandene Nummern bleiben unverändert; manuell vergebene Nummern zählen beim Hochzählen mit.'))),
      h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, 'Grundart'), h('th', null, 'Muster'), h('th', null, 'Vorschau'))), body)),
      h('div', { class: 'toolbar toolbar-top' }, h('button', {
        class: 'btn primary', type: 'button',
        onclick: async (ev) => {
          const b = ev.currentTarget; b.disabled = true;
          try {
            const patterns = {};
            inputs.forEach((inp, t) => { patterns[t] = inp.value; });
            await api('PUT', '/api/admin/inventory-patterns', { patterns });
            toast('Muster gespeichert.');
            for (const p of d.patterns) await preview(p);
          } catch (e) { toast(e.message, true); } finally { b.disabled = false; }
        },
      }, 'Muster speichern')));
    const serWrap = h('div');
    box.append(serWrap);
    await seriesSection(serWrap, d.year);
  }

  // ------------------------------------------------------------------ Schulträger: weitere Nummernkreise
  function seriesDialog(sr, d, onSaved) {
    const isNew = !sr;
    const v = sr || { itemType: 'book', name: '', category: '', pattern: '' };
    const f = {
      name: h('input', { type: 'text', maxlength: '80', value: v.name, placeholder: 'z. B. Neuanschaffungen Tablets' }),
      itemType: select(Object.entries(TYPES), v.itemType, () => preview()),
      category: h('input', { type: 'text', maxlength: '80', value: v.category || '', list: 'serCats', autocomplete: 'off', placeholder: 'optional' }),
      pattern: h('input', { type: 'text', class: 'mono', maxlength: '60', value: v.pattern, placeholder: 'z. B. NB{YY}-{NNNN}', autocapitalize: 'characters', autocomplete: 'off', spellcheck: 'false', oninput: () => dPreview() }),
    };
    const out = h('div', { 'aria-live': 'polite', class: 'seriesprev' });
    const dl = h('datalist', { id: 'serCats' }, (d.categories || []).map((c) => h('option', { value: c })));
    let seq = 0;
    async function preview() {
      const my = ++seq;
      const p = f.pattern.value.trim();
      if (!p) { clear(out); return; }
      try {
        const r = await api('GET', '/api/inventory/preview?' + qs({ type: f.itemType.value, year: d.year, pattern: p }));
        if (my !== seq) return;
        clear(out);
        if (!r.ok) out.append(h('span', { class: 'form-error' }, r.error || 'Ungültiges Muster.'));
        else out.append('Nächste freie Nummer: ', h('span', { class: 'mono' }, r.numbers[0]), h('span', { class: 'sub' }, `für ${d.year}`));
      } catch (e) { if (my === seq) { clear(out); out.append(h('span', { class: 'form-error' }, e.message)); } }
    }
    const dPreview = debounce(preview, 300);
    preview();
    modal({
      title: isNew ? 'Neuer Nummernkreis' : 'Nummernkreis bearbeiten', wide: true,
      body: h('div', { class: 'form-grid' },
        field('Name', f.name, 'Erscheint bei der Auswahl beim Anlegen eines Mediums.', 'full'),
        field('Grundart', f.itemType),
        field('Kategorie (optional)', f.category, 'Medien dieser Kategorie erhalten automatisch Nummern aus diesem Kreis. Je Grundart und Kategorie gibt es nur einen Kreis.'),
        field('Muster', f.pattern, 'Platzhalter {YY} (zweistelliges Anschaffungsjahr), {YYYY} und {NNNN} (laufende Nummer, mindestens so viele Stellen wie N). Beispiel: NB{YY}-{NNNN} → NB24-0001', 'full'),
        h('div', { class: 'field full' }, out), dl),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Speichern', kind: 'primary',
        onClick: async (x) => {
          const body = { name: f.name.value, itemType: f.itemType.value, category: f.category.value, pattern: f.pattern.value };
          if (isNew) await api('POST', '/api/admin/inventory-series', body); else await api('PUT', '/api/admin/inventory-series/' + encodeURIComponent(sr.id), body);
          toast('Nummernkreis gespeichert.'); x.close(); onSaved();
        },
      }],
    });
  }

  async function seriesSection(wrap, year) {
    const d = await api('GET', '/api/inventory/series');
    d.year = d.year || year;
    clear(wrap);
    const reload = () => seriesSection(wrap, year).catch((e) => { clear(wrap); wrap.append(errorBox(e)); });
    wrap.append(h('h2', null, 'Weitere Nummernkreise'),
      h('div', { class: 'card' },
        h('p', null, 'Neben dem Muster je Grundart können Sie weitere Nummernkreise anlegen, z. B. für eine Neuanschaffung, ein Projekt oder eine Schule. Ein Kreis zählt unabhängig von den anderen. Er gilt für neu angelegte Medien: entweder automatisch über die Kategorie oder durch Auswahl beim Anlegen.'),
        h('p', { class: 'muted' }, 'Nummern bleiben schulübergreifend eindeutig, auch wenn zwei Kreise dasselbe Präfix verwenden würden.')),
      h('div', { class: 'toolbar' }, h('button', { class: 'btn primary', type: 'button', onclick: () => seriesDialog(null, d, reload) }, '+ Neuer Nummernkreis')));
    if (!d.series.length) { wrap.append(h('div', { class: 'card' }, emptyBox('Noch keine weiteren Nummernkreise.'))); return; }
    wrap.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
      h('thead', null, h('tr', null, h('th', null, 'Name'), h('th', null, 'Grundart'), h('th', null, 'Kategorie'), h('th', null, 'Muster'), h('th', null, 'Beispiel'), h('th', null, ''))),
      h('tbody', null, d.series.map((x) => h('tr', null,
        h('td', null, h('strong', null, x.name)), h('td', null, x.typeLabel), h('td', null, x.category || h('span', { class: 'muted' }, 'bei Auswahl')),
        h('td', { class: 'mono' }, x.pattern), h('td', { class: 'mono' }, x.example),
        h('td', { class: 'actions' },
          h('button', { class: 'btn small', type: 'button', onclick: () => seriesDialog(x, d, reload) }, 'Bearbeiten'),
          h('button', { class: 'btn small danger', type: 'button', onclick: async () => {
            if (!(await confirmBox('Nummernkreis löschen?', `„${x.name}“ wird gelöscht. Bereits vergebene Inventarnummern bleiben unverändert; neue Medien erhalten wieder Nummern nach dem Muster ihrer Grundart.`, 'Löschen', true))) return;
            try { await api('DELETE', '/api/admin/inventory-series/' + encodeURIComponent(x.id)); toast('Nummernkreis gelöscht.'); reload(); } catch (e) { toast(e.message, true); }
          } }, 'Löschen'))))))));
  }

  // ------------------------------------------------------------------ Schulträger: Grundarten
  // Die drei Katalogarten (Buch, Zeitschrift, CD) sind fest. Tablet und Arbeitsmittel lassen nur „Gerätename = Inventarnummer“ zu. Eigene Grundarten verhalten
  // sich wie Tablets und Arbeitsmittel (Geräte) und gelten für alle Schulen.

  function kindDialog(k, onSaved) {
    const isNew = !k;
    const v = k || { label: '', labelPl: '', icon: '', creatorLabel: 'Hersteller', loanDays: 14, likeType: '', note: '', device: true, carrierOnly: false, metaSync: false };
    const f = {
      label: h('input', { type: 'text', maxlength: '40', value: v.label, placeholder: 'z. B. Beamer' }),
      labelPl: h('input', { type: 'text', maxlength: '40', value: v.labelPl || '', placeholder: 'leer = wie Einzahl' }),
      icon: h('input', { type: 'text', maxlength: '16', value: v.icon || '', placeholder: '📦', class: 'icon-in', autocomplete: 'off' }),
      creatorLabel: h('input', { type: 'text', maxlength: '30', value: v.creatorLabel || 'Hersteller' }),
      loanDays: h('input', { type: 'number', min: '1', max: '365', value: String(v.loanDays ?? 14) }),
      note: h('input', { type: 'text', maxlength: '300', value: v.note || '' }),
      carrierOnly: h('input', { type: 'checkbox', checked: !!v.carrierOnly }),
      metaSync: h('input', { type: 'checkbox', checked: !!v.metaSync }),
    };
    const likeLabel = (t) => (t ? (TYPES[t] || t) : 'keine');
    if (isNew) {
      f.likeType = select([['', 'keine – Schadenarten selbst anlegen'], ...['tablet', 'equipment'].filter((t) => TYPES[t]).map((t) => [t, 'wie ' + TYPES[t]])], '', null, { 'aria-label': 'Schadenarten übernehmen von' });
      f.pattern = h('input', { type: 'text', class: 'mono', maxlength: '60', value: '', placeholder: 'leer = Vorschlag aus der Bezeichnung', autocapitalize: 'characters', autocomplete: 'off', spellcheck: 'false' });
    }
    const device = v.device !== false;
    modal({
      title: isNew ? 'Neue Grundart' : `Grundart „${k.label}“ bearbeiten`, wide: true,
      body: h('div', { class: 'form-grid' },
        field('Bezeichnung (Einzahl)', f.label, device ? 'So heißt die Grundart in Listen und beim Medium, z. B. Beamer. ' : 'So heißt die Grundart in Listen, Filtern und beim Medium.'),
        field('Bezeichnung (Mehrzahl)', f.labelPl, 'Für Filter, Stöbern und Statistik, z. B. Beamer oder Lautsprecher.'),
        field('Symbol', f.icon, 'Ein Emoji, z. B. 📽️ (Windows: Windows-Taste + Punkt). Leer = 📦.'),
        field('Bezeichnung des Feldes Autor/Hersteller', f.creatorLabel, 'z. B. Autor, Interpret, Hersteller, Marke.'),
        field('Leihfrist (Tage)', f.loanDays, 'Gilt für alle Schulen. Abweichungen je Schule stellen Sie unter „Schulen“ ein, eine Kategorie der Schule kann sie ebenfalls überschreiben.'),
        h('div', { class: 'field' }, h('label', null, 'Neue Medien anlegen'),
          h('label', { class: 'check' }, f.carrierOnly, 'nur der Schulträger'),
          h('div', { class: 'hint' }, device ? 'Mit Häkchen legen die Schulen keine Medien dieser Grundart an (z. B. Tablets, die der Schulträger per Excel-Import übernimmt). Sie bearbeiten und verleihen sie aber wie gewohnt.' : 'Mit Häkchen legen die Schulen keine Medien dieser Grundart an; sie bearbeiten und verleihen vorhandene wie gewohnt.')),
        device ? null : h('div', { class: 'field' }, h('label', null, 'Metadaten-Abgleich'),
            h('label', { class: 'check' }, f.metaSync, 'Katalogdaten regelmäßig mit den Katalogquellen abgleichen'),
            h('div', { class: 'hint' }, 'Nur Titel mit ISBN, EAN oder ISSN. Unterschiede gelten erst, wenn alle Schulen mit Exemplaren bestätigt haben (Metadaten-Manager).')),
        isNew ? field('Schadenarten übernehmen von', f.likeType, 'Die Schadenarten dieser Grundart gelten sofort auch für die neue Grundart (in allen Schulen). Später pflegen die Bibliotheksadmins sie unter „Schadenarten“.')
          : field('Schadenarten-Vorlage', h('input', { type: 'text', value: likeLabel(k.likeType), readOnly: true }), 'Nur beim Anlegen wählbar; die Schadenarten pflegen die Bibliotheksadmins unter „Schadenarten“.'),
        isNew ? field('Nummernmuster', f.pattern, 'Z. B. BE{YY}-{NNNN} → BE24-0001. Ändern können Sie es später unter „Inventarnummern“.') : null,
        field('Bemerkung', f.note, 'Nur für die Verwaltung (optional).', 'full'),
        !isNew ? h('div', { class: 'field full' }, h('div', { class: 'hint' }, `Technischer Schlüssel: ${k.key} (bleibt fest; er steht in Importen und im Protokoll). Art: ${device ? 'Gerät/Gegenstand' : 'Katalogmedium mit Katalogdaten und Stöbern'}.`)) : null),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Speichern', kind: 'primary',
        onClick: async (x) => {
          const body = { label: f.label.value, labelPl: f.labelPl.value, icon: f.icon.value, creatorLabel: f.creatorLabel.value, loanDays: f.loanDays.value === '' ? null : Number(f.loanDays.value), note: f.note.value, carrierOnly: f.carrierOnly.checked };
          if (!device) body.metaSync = f.metaSync.checked;
          if (isNew) {
            body.likeType = f.likeType.value; body.pattern = f.pattern.value;
            const r = await api('POST', '/api/admin/kinds', body);
            toast(`Grundart angelegt. Nummernmuster: ${r.pattern}`);
          } else {
            await api('PUT', '/api/admin/kinds/' + encodeURIComponent(k.key), body);
            toast('Grundart gespeichert.');
          }
          x.close(); onSaved();
        },
      }],
    });
    f.label.focus();
  }

  async function viewKinds(box) {
    const d = await refreshKinds();
    if (state.me) state.me.kinds = d.kinds;
    const reload = () => renderRoute();
    const usageText = (u) => {
      if (!u) return '–';
      const parts = [u.items ? plural(u.items, 'Medium', 'Medien') : '', u.categories ? plural(u.categories, 'Kategorie', 'Kategorien') : '', u.series ? plural(u.series, 'Nummernkreis', 'Nummernkreise') : ''].filter(Boolean);
      return parts.length ? parts.join(', ') : 'nicht verwendet';
    };
    // Schalter „Metadaten-Abgleich“ (nur Katalogmedien): wirkt sofort
    const syncCell = (k) => {
      if (k.device) return h('span', { class: 'muted' }, '–');
      const cb = h('input', { type: 'checkbox', checked: !!k.metaSync, 'aria-label': `Metadaten-Abgleich für ${k.labelPl}` });
      cb.addEventListener('change', async () => {
        const want = cb.checked;
        cb.disabled = true;
        try {
          await api('PUT', '/api/admin/kinds/' + encodeURIComponent(k.key), { metaSync: want });
          k.metaSync = want;
          toast(want ? `Metadaten-Abgleich für ${k.labelPl} eingeschaltet.` : `Metadaten-Abgleich für ${k.labelPl} ausgeschaltet.`);
        } catch (e) { cb.checked = !want; toast(e.message, true); }
        cb.disabled = false;
      });
      return h('label', { class: 'check' }, cb, 'ein');
    };
    // Medien, Kategorien und Nummernkreise verhindern das Löschen
    const blocking = (u) => (u ? u.items + u.categories + u.series : 0);
    box.append(h('h1', null, 'Grundarten'),
      h('div', { class: 'card' },
        h('p', null, 'Eine Grundart bestimmt, wie sich ein Medium verhält: Leihfrist, Nummernmuster, Schadenarten sowie Bezeichnung und Symbol in Filtern, Listen und Statistik. Alle Grundarten lassen sich hier bearbeiten; sie gelten für alle Schulen.'),
        h('ul', { class: 'plainlist' },
          h('li', null, 'Katalogmedien (Buch, Zeitschrift, CD) haben Katalogdaten: Abruf per ISBN, Stöbern, Selbstverlängerung und – wenn eingeschaltet – den Metadaten-Abgleich. Neue Grundarten sind immer Geräte bzw. Gegenstände (ohne Katalogdaten).'),
          h('li', null, 'Leihfrist: gilt für alle Schulen. Eine Schule kann je Grundart abweichen (Schulen → Bearbeiten), eine Kategorie der Schule ebenso; die Kategorie hat Vorrang.'),
          h('li', null, '„Nur der Schulträger“: Medien dieser Grundart legen die Schulen nicht selbst an – z. B. Tablets, die der Schulträger über den Geräte-Import (Excel) übernimmt. Bearbeiten und verleihen dürfen die Schulen sie wie gewohnt.'),
          h('li', null, 'Eine Grundart lässt sich löschen, sobald kein Medium, keine Kategorie und kein Nummernkreis sie mehr verwendet. Der technische Schlüssel bleibt nach dem Anlegen unverändert, auch wenn Sie die Bezeichnung ändern.'))),
      h('div', { class: 'toolbar' }, h('button', { class: 'btn primary', type: 'button', onclick: () => kindDialog(null, reload) }, '+ Neue Grundart')),
      h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, 'Grundart'), h('th', null, 'Art'), h('th', null, 'Leihfrist'), h('th', null, 'Anlegen'), h('th', null, 'Feld Hersteller'), h('th', null, 'Metadaten-Abgleich'), h('th', null, 'Verwendung'), h('th', null, ''))),
        h('tbody', null, d.kinds.map((k) => h('tr', { 'data-kind': k.key },
          h('td', null, h('strong', null, `${k.icon} ${k.label}`), h('span', { class: 'sub' }, `Mehrzahl: ${k.labelPl} · Schlüssel: `), h('span', { class: 'sub mono' }, k.key)),
          h('td', null, k.device ? badge('Gerät') : badge('Katalogmedium', 'ok')),
          h('td', null, `${k.loanDays} ${k.loanDays === 1 ? 'Tag' : 'Tage'}`),
          h('td', null, k.carrierOnly ? badge('nur Schulträger', 'warn') : h('span', { class: 'muted' }, 'Schulen')),
          h('td', null, k.creatorLabel),
          h('td', null, syncCell(k)),
          h('td', null, usageText(k.usage)),
          h('td', { class: 'actions' },
            h('button', { class: 'btn small', type: 'button', onclick: () => kindDialog(k, reload) }, 'Bearbeiten'),
            h('button', {
              class: 'btn small danger', type: 'button', disabled: blocking(k.usage) > 0, title: blocking(k.usage) > 0 ? 'Wird noch verwendet: ' + usageText(k.usage) : 'Grundart löschen',
              onclick: async () => {
                if (!(await confirmBox('Grundart löschen?', `„${k.label}“ wird gelöscht, ebenso ihr Nummernmuster. Schadenarten, die nur für diese Grundart galten, entfallen.`, 'Löschen', true))) return;
                try { await api('DELETE', '/api/admin/kinds/' + encodeURIComponent(k.key)); toast('Grundart gelöscht.'); reload(); } catch (e) { toast(e.message, true); }
              },
            }, 'Löschen'))))))));
  }

  // ------------------------------------------------------------------ Schulträger: Etiketten-Layouts
  async function viewLabelLayouts(box) {
    const d = await api('GET', '/api/label-layouts');
    const layouts = d.layouts;
    const reload = () => renderRoute();
    const open = (init) => { clear(box); labelEditor(box, init, reload); window.scrollTo(0, 0); };
    const baseSpec = () => { const def = layouts.find((x) => x.isDefault) || layouts[0]; return cloneJson(def ? def.spec : DEFAULT_LABEL_SPEC); };
    const sampleItem = LABEL_SAMPLES[0].item;
    const varRows = LABEL_VARS.map((v) => h('tr', null, h('td', { class: 'mono' }, '{' + v.key + '}'), h('td', null, v.label), h('td', null, expandLabelText('{' + v.key + '}', sampleItem, { n: 1, count: 1 }) || '–')));
    box.append(h('h1', null, 'Etiketten-Layouts'),
      h('div', { class: 'card' },
        h('p', null, 'Hier legen Sie fest, wie die Etiketten mit Inventarnummer und Barcode aussehen. Ein Layout beschreibt den Bogen oder die Rolle, die Maße des Etiketts und die Felder darauf. Beim Drucken wählen die Schulen eines der Layouts; das Standard-Layout ist vorgewählt.'),
        h('ul', { class: 'plainlist' },
          h('li', null, 'Alle Maße sind Millimeter. Felder platzieren Sie in der Vorschau mit der Maus (verschieben, Größe über den Griff unten rechts) oder über die Zahlenfelder.'),
          h('li', null, 'Text und Barcode nehmen Variablen auf, z. B. „Inv.-Nr. {invNo}“. Der Wert kommt beim Druck aus dem jeweiligen Medium. Umformungen: {title|upper} (Großbuchstaben), {title|lower}, {title|max:30} (auf 30 Zeichen kürzen).'),
          h('li', null, 'Bögen: Spalten, Zeilen, Abstände und Ränder bestimmen das Raster; beim Druck lässt sich ein angebrochener Bogen ab einer beliebigen Position bedrucken. Etikettendrucker mit Rolle: „Rolle“ wählen, dann ist die Seite so groß wie das Etikett.'),
          h('li', null, 'Mit dem Testdruck prüfen Sie ein Layout auf Papier, bevor Sie es verwenden (mit Rahmen um jedes Etikett).')),
        h('details', null, h('summary', null, 'Alle Variablen anzeigen'),
          h('div', { class: 'table-wrap' }, h('table', { class: 'data' }, h('thead', null, h('tr', null, h('th', null, 'Variable'), h('th', null, 'Bedeutung'), h('th', null, 'Beispiel'))), h('tbody', null, varRows))))),
      h('div', { class: 'toolbar' }, h('button', { class: 'btn primary', type: 'button', disabled: layouts.length >= (d.max || 50), onclick: () => open({ name: '', note: '', spec: baseSpec() }) }, '+ Neues Layout')),
      h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, 'Layout'), h('th', null, 'Format'), h('th', null, 'Felder'), h('th', null, ''))),
        h('tbody', null, layouts.map((l) => h('tr', null,
          h('td', null, h('strong', null, l.name), l.isDefault ? [' ', badge('Standard', 'ok')] : null, l.note ? h('span', { class: 'sub' }, l.note) : null),
          h('td', null, labelSummary(l.spec)),
          h('td', null, String((l.spec.elements || []).length)),
          h('td', { class: 'actions' },
            h('button', { class: 'btn small', type: 'button', onclick: () => open({ id: l.id, name: l.name, note: l.note || '', spec: l.spec }) }, 'Bearbeiten'),
            h('button', { class: 'btn small', type: 'button', onclick: () => open({ name: l.name + ' (Kopie)', note: l.note || '', spec: cloneJson(l.spec) }) }, 'Duplizieren'),
            l.isDefault ? null : h('button', { class: 'btn small', type: 'button', title: 'Dieses Layout beim Drucken vorwählen', onclick: async () => { try { await api('POST', `/api/admin/label-layouts/${l.id}/default`); toast('Standard-Layout geändert.'); reload(); } catch (e) { toast(e.message, true); } } }, 'Als Standard'),
            h('button', {
              class: 'btn small danger', type: 'button', disabled: l.isDefault, title: l.isDefault ? 'Das Standard-Layout lässt sich nicht löschen.' : 'Layout löschen',
              onclick: async () => {
                if (!(await confirmBox('Layout löschen?', `„${l.name}“ wird gelöscht. Beim Drucken steht es dann nicht mehr zur Auswahl.`, 'Löschen', true))) return;
                try { await api('DELETE', '/api/admin/label-layouts/' + l.id); toast('Layout gelöscht.'); reload(); } catch (e) { toast(e.message, true); }
              },
            }, 'Löschen'))))))));
  }

  // Editor: Papier und Etikett (Zahlenfelder), Gestaltung (Vorschau zum Anfassen, Elementliste, Eigenschaften, Variablen), Testdruck
  function labelEditor(box, init, done) {
    const ed = { id: init.id || null, spec: normalizeLabelSpec(init.spec), sel: 0, sample: 0, zoom: 1, dirty: false };
    if (!ed.spec.elements.length) ed.sel = -1;
    const S = () => ed.spec;
    const cur = () => (ed.sel >= 0 ? S().elements[ed.sel] || null : null);
    const nameIn = h('input', { type: 'text', maxlength: '80', value: init.name || '', placeholder: 'z. B. Rückenschild 38 × 21 mm', oninput: () => { ed.dirty = true; } });
    const noteIn = h('input', { type: 'text', maxlength: '300', value: init.note || '', oninput: () => { ed.dirty = true; } });
    const errBox = h('div', { class: 'form-error', role: 'alert' });
    const settingsBox = h('div');
    const infoBox = h('div', { class: 'lbl-info' });
    const canvasBox = h('div', { class: 'lbl-canvas-wrap', tabindex: '0', 'aria-label': 'Vorschau des Etiketts. Mit den Pfeiltasten verschieben Sie das gewählte Element.' });
    const listBox = h('div');
    const propsBox = h('div');
    const sheetBox = h('div');
    let propInputs = {};
    let bcNoteBox = null;
    const sampleItem = () => (LABEL_SAMPLES[ed.sample] || LABEL_SAMPLES[0]).item;

    // ---- Zusammenhänge sichern
    const roundEl = (el) => { for (const k of ['x', 'y', 'w', 'h']) el[k] = mmNum(el[k]); };
    const clampElements = () => {
      const l = S().label;
      for (const el of S().elements) {
        el.w = Math.min(el.w, l.width); el.h = Math.min(el.h, l.height);
        el.x = clampNum(el.x, 0, l.width - el.w); el.y = clampNum(el.y, 0, l.height - el.h);
        roundEl(el);
      }
    };
    const applyNormal = () => { const n = normalizeLabelSpec(S()); ed.spec.page = n.page; ed.spec.grid = n.grid; };
    const changed = () => { ed.dirty = true; applyNormal(); clampElements(); drawInfo(); drawCanvas(); drawSheet(); drawList(); drawProps(); };

    // ---- Papier und Etikett
    const numField = (label, get, key, o, hint) => {
      const inp = h('input', { type: 'number', min: String(o.min), max: String(o.max), step: String(o.step || 0.1), value: String(get()[key]) });
      inp.addEventListener('change', () => {
        const v = Number(String(inp.value).replace(',', '.'));
        if (Number.isFinite(v)) { const c = clampNum(v, o.min, o.max); get()[key] = o.int ? Math.round(c) : mmNum(c); }
        inp.value = String(get()[key]);
        changed();
      });
      return field(label, inp, hint);
    };
    const applyPreset = (i) => {
      const pr = LABEL_PRESETS[Number(i)];
      if (!pr) return;
      const s = S();
      const wr = pr.w / s.label.width; const hr = pr.h / s.label.height;
      s.label.width = pr.w; s.label.height = pr.h;
      // die Felder wachsen bzw. schrumpfen mit dem Etikett (Schriftgrößen bleiben)
      for (const el of s.elements) {
        el.x *= wr; el.w *= wr; el.y *= hr;
        if (el.type !== 'rule') el.h *= hr;
        el.x = mmNum(Math.round(el.x * 10) / 10); el.y = mmNum(Math.round(el.y * 10) / 10);
        el.w = mmNum(Math.round(el.w * 10) / 10); el.h = mmNum(el.type === 'rule' ? el.h : Math.round(el.h * 10) / 10);
      }
      if (pr.roll) { s.mode = 'roll'; } else {
        s.mode = 'sheet';
        s.page.paper = 'A4'; s.page.width = LABEL_PAPERS.A4[0]; s.page.height = LABEL_PAPERS.A4[1];
        s.grid = { cols: pr.cols, rows: pr.rows, gapX: pr.gapX, gapY: pr.gapY };
        const centered = (total, used) => Math.max(0, Math.round(((total - used) / 2) * 20) / 20);
        s.page.marginLeft = pr.ml !== undefined ? pr.ml : centered(s.page.width, pr.cols * pr.w + (pr.cols - 1) * pr.gapX);
        s.page.marginTop = pr.mt !== undefined ? pr.mt : centered(s.page.height, pr.rows * pr.h + (pr.rows - 1) * pr.gapY);
      }
      drawSettings(); changed();
    };
    function drawSettings() {
      clear(settingsBox);
      const s = S();
      const modeSel = select([['sheet', 'Bogen mit mehreren Etiketten'], ['roll', 'Etikettendrucker (Rolle, ein Etikett je Seite)']], s.mode, (v) => {
        const wasRoll = s.mode === 'roll';
        s.mode = v;
        if (wasRoll && v === 'sheet') { // von der Rolle zum Bogen: A4 mit so vielen Etiketten, wie hineinpassen
          s.page = { paper: 'A4', width: 210, height: 297, marginTop: 8, marginLeft: 8 };
          s.grid = { cols: Math.max(1, Math.floor(194 / s.label.width)), rows: Math.max(1, Math.floor(281 / s.label.height)), gapX: 0, gapY: 0 };
        }
        drawSettings(); changed();
      }, { 'aria-label': 'Druckart' });
      const presetSel = select([['', 'Vorlage wählen …'], ...LABEL_PRESETS.map((p, i) => [String(i), p.name])], '', (v) => { if (v) applyPreset(v); }, { 'aria-label': 'Vorlage' });
      const grid = h('div', { class: 'form-grid' },
        field('Druckart', modeSel), field('Maße aus einer Vorlage übernehmen', presetSel, 'Richtwerte gängiger Etiketten; die Felder werden proportional angepasst. Bitte mit dem Datenblatt Ihrer Etiketten vergleichen und mit einem Testdruck prüfen.'));
      if (s.mode === 'sheet') {
        const paperSel = select([['A4', 'A4 (210 × 297 mm)'], ['A5', 'A5 (148 × 210 mm)'], ['Letter', 'Letter (215,9 × 279,4 mm)'], ['custom', 'Eigenes Format']], s.page.paper, (v) => { s.page.paper = v; drawSettings(); changed(); }, { 'aria-label': 'Papierformat' });
        grid.append(field('Papierformat', paperSel));
        if (s.page.paper === 'custom') grid.append(numField('Papierbreite (mm)', () => S().page, 'width', { min: 20, max: 1000 }), numField('Papierhöhe (mm)', () => S().page, 'height', { min: 20, max: 1500 }));
      }
      grid.append(numField('Breite des Etiketts (mm)', () => S().label, 'width', { min: 5, max: 300 }), numField('Höhe des Etiketts (mm)', () => S().label, 'height', { min: 5, max: 300 }));
      if (s.mode === 'sheet') {
        grid.append(
          numField('Spalten', () => S().grid, 'cols', { min: 1, max: 30, step: 1, int: true }), numField('Zeilen', () => S().grid, 'rows', { min: 1, max: 60, step: 1, int: true }),
          numField('Abstand zwischen den Spalten (mm)', () => S().grid, 'gapX', { min: 0, max: 50 }), numField('Abstand zwischen den Zeilen (mm)', () => S().grid, 'gapY', { min: 0, max: 50 }),
          numField('Rand oben bis zur ersten Zeile (mm)', () => S().page, 'marginTop', { min: 0, max: 200 }), numField('Rand links bis zur ersten Spalte (mm)', () => S().page, 'marginLeft', { min: 0, max: 200 }));
      }
      const border = h('input', { type: 'checkbox', checked: !!s.label.border, onchange: (e) => { S().label.border = e.target.checked; changed(); } });
      grid.append(numField('Eckenradius des Rahmens (mm)', () => S().label, 'radius', { min: 0, max: 10 }),
        h('div', { class: 'field' }, h('label', null, 'Rahmen'), h('label', { class: 'check' }, border, 'Rahmen um jedes Etikett drucken')));
      settingsBox.append(grid);
    }
    function drawInfo() {
      clear(infoBox);
      const s = S(); const g = labelGridInfo(s);
      if (s.mode === 'roll') { infoBox.append(h('p', { class: 'muted' }, `Ein Etikett je Seite; die Seite ist ${fmtMm(s.label.width)} × ${fmtMm(s.label.height)} mm groß. Im Druckdialog des Browsers diese Papiergröße (bzw. „Papiergröße der Seite verwenden“) einstellen.`)); return; }
      infoBox.append(h('p', { class: 'muted' }, `${g.per} Etiketten je Bogen · das Raster belegt ${fmtMm(g.needW)} × ${fmtMm(g.needH)} mm von ${fmtMm(s.page.width)} × ${fmtMm(s.page.height)} mm.`));
      if (!g.okW || !g.okH) infoBox.append(h('p', { class: 'form-error' }, `Das Raster ist zu ${!g.okW ? 'breit' : 'hoch'} für das Papier. Bitte Spalten, Zeilen, Abstände oder Ränder verkleinern.`));
    }

    // ---- Elemente
    const typeName = { text: 'Text', barcode: 'Barcode', rule: 'Linie', box: 'Rahmen' };
    const elTitle = (el) => typeName[el.type] + (el.text ? ': ' + el.text : '');
    function addEl(type) {
      if (S().elements.length >= 30) { toast('Ein Etikett kann höchstens 30 Elemente enthalten.', true); return; }
      const l = S().label;
      const w = mmNum(Math.max(3, l.width - 6)), x = mmNum(Math.max(0, Math.min(3, (l.width - w) / 2)));
      const mk = (hh) => { const hv = mmNum(Math.min(hh, l.height)); return { x, w: Math.min(w, l.width), h: hv, y: mmNum(Math.max(0, Math.min(2, l.height - hv))) }; };
      let el;
      if (type === 'text') el = labelTextEl(Object.assign(mk(6), { text: '{title}' }));
      else if (type === 'barcode') el = Object.assign({ type: 'barcode', text: '{invNo}', size: 8, showText: false }, mk(9));
      else if (type === 'rule') el = Object.assign({ type: 'rule' }, mk(0.3));
      else el = Object.assign({ type: 'box', stroke: 0.3 }, mk(Math.max(3, l.height - 4)));
      S().elements.push(el);
      ed.sel = S().elements.length - 1;
      changed();
    }
    function moveEl(i, dir) {
      const a = S().elements; const j = i + dir;
      if (j < 0 || j >= a.length) return;
      [a[i], a[j]] = [a[j], a[i]];
      if (ed.sel === i) ed.sel = j; else if (ed.sel === j) ed.sel = i;
      changed();
    }
    function removeEl(i) {
      S().elements.splice(i, 1);
      if (ed.sel >= S().elements.length) ed.sel = S().elements.length - 1;
      changed();
    }
    function drawList() {
      clear(listBox);
      const a = S().elements;
      listBox.append(h('div', { class: 'toolbar' },
        h('button', { class: 'btn small', type: 'button', onclick: () => addEl('text') }, '+ Text'),
        h('button', { class: 'btn small', type: 'button', onclick: () => addEl('barcode') }, '+ Barcode'),
        h('button', { class: 'btn small', type: 'button', onclick: () => addEl('rule') }, '+ Linie'),
        h('button', { class: 'btn small', type: 'button', onclick: () => addEl('box') }, '+ Rahmen')));
      if (!a.length) { listBox.append(h('p', { class: 'muted' }, 'Das Etikett ist noch leer.')); return; }
      listBox.append(h('ol', { class: 'lbl-elist' }, a.map((el, i) => h('li', { class: i === ed.sel ? 'sel' : '' },
        h('button', { class: 'lbl-elist-name', type: 'button', onclick: () => { ed.sel = i; drawList(); drawProps(); drawCanvas(); } }, elTitle(el)),
        h('button', { class: 'btn ghost icon small', type: 'button', 'aria-label': 'Nach vorn (weiter oben in der Liste)', title: 'Nach oben', disabled: i === 0, onclick: () => moveEl(i, -1) }, '↑'),
        h('button', { class: 'btn ghost icon small', type: 'button', 'aria-label': 'Nach hinten (weiter unten in der Liste)', title: 'Nach unten', disabled: i === a.length - 1, onclick: () => moveEl(i, 1) }, '↓'),
        h('button', { class: 'btn ghost icon small', type: 'button', 'aria-label': 'Element löschen', title: 'Löschen', onclick: () => removeEl(i) }, '✕')))));
    }
    const barcodeNote = (el) => {
      const v = expandLabelText(el.text, sampleItem(), { n: 1, count: 1 }).toUpperCase();
      const chars = [...v].filter((c) => C39[c]).length;
      if (!chars) return { text: 'Der Barcode ist mit dem Beispiel leer (Code 39 kennt Ziffern, Großbuchstaben und - . $ / + % Leerzeichen).', bad: true };
      const narrow = el.w / ((chars + 2) * 16 + 20);
      return { text: `Schmalster Balken ≈ ${narrow.toFixed(2)} mm` + (narrow < 0.19 ? ' – zu fein für viele Scanner. Den Barcode breiter machen oder den Inhalt kürzen.' : ''), bad: narrow < 0.19 };
    };
    function updateBcNote() {
      const el = cur();
      if (!bcNoteBox || !el || el.type !== 'barcode') return;
      const n = barcodeNote(el);
      bcNoteBox.textContent = n.text;
      bcNoteBox.className = 'hint' + (n.bad ? ' bad' : '');
    }
    const elChanged = () => { ed.dirty = true; drawCanvas(); drawList(); drawSheetSoon(); updateBcNote(); };
    function syncProps() {
      const el = cur();
      if (!el) return;
      for (const k of ['x', 'y', 'w', 'h']) if (propInputs[k]) propInputs[k].value = String(el[k]);
      updateBcNote();
    }
    function insertVar(inp, s) {
      const a = inp.selectionStart == null ? inp.value.length : inp.selectionStart;
      const b = inp.selectionEnd == null ? a : inp.selectionEnd;
      inp.value = inp.value.slice(0, a) + s + inp.value.slice(b);
      inp.focus();
      inp.setSelectionRange(a + s.length, a + s.length);
      inp.dispatchEvent(new Event('input'));
    }
    function drawProps() {
      clear(propsBox);
      propInputs = {}; bcNoteBox = null;
      const el = cur();
      if (!el) { propsBox.append(h('p', { class: 'muted' }, 'Wählen Sie ein Element in der Vorschau oder in der Liste, um es zu bearbeiten, oder fügen Sie mit den Schaltflächen oben ein neues hinzu.')); return; }
      const l = S().label;
      const bounds = { x: () => l.width - el.w, y: () => l.height - el.h, w: () => l.width - el.x, h: () => l.height - el.y };
      const num = (label, key, min, max, step, hint) => {
        const inp = h('input', { type: 'number', min: String(min), step: String(step), value: String(el[key]) });
        propInputs[key] = inp;
        inp.addEventListener('input', () => {
          const v = Number(String(inp.value).replace(',', '.'));
          if (!Number.isFinite(v) || inp.value === '') return;
          const hi = typeof max === 'function' ? max() : max;
          el[key] = mmNum(clampNum(v, min, Math.max(min, hi)));
          elChanged();
        });
        inp.addEventListener('change', () => { inp.value = String(el[key]); });
        return field(label, inp, hint);
      };
      const check = (label, key) => h('label', { class: 'check' }, h('input', { type: 'checkbox', checked: !!el[key], onchange: (e) => { el[key] = e.target.checked; elChanged(); } }), label);
      const pick = (label, key, opts) => field(label, select(opts, el[key], (v) => { el[key] = v; elChanged(); }));
      const grid = h('div', { class: 'form-grid' });
      propsBox.append(h('h3', null, typeName[el.type]), grid);
      if (el.type === 'text' || el.type === 'barcode') {
        const txt = h('input', { type: 'text', maxlength: el.type === 'text' ? '200' : '100', value: el.text || '', placeholder: el.type === 'text' ? 'z. B. Inv.-Nr. {invNo}' : '{invNo}' });
        txt.addEventListener('input', () => { el.text = txt.value; elChanged(); });
        propInputs.text = txt;
        grid.append(field(el.type === 'text' ? 'Text' : 'Barcode-Inhalt (Code 39)', txt, 'Variablen einsetzen: unten anklicken oder in geschweiften Klammern tippen. Umformungen: {title|upper}, {title|lower}, {title|max:30}.', 'full'));
        grid.append(h('div', { class: 'field full' }, h('div', { class: 'lbl-chips' }, LABEL_VARS.map((v) => h('button', {
          class: 'lbl-chip', type: 'button', title: '{' + v.key + '}', onmousedown: (e) => e.preventDefault(), onclick: () => insertVar(txt, '{' + v.key + '}'),
        }, v.label)))));
      }
      grid.append(num('Abstand links (mm)', 'x', 0, bounds.x, 0.1), num('Abstand oben (mm)', 'y', 0, bounds.y, 0.1),
        num('Breite (mm)', 'w', 0.1, bounds.w, 0.1), num(el.type === 'rule' ? 'Dicke (mm)' : 'Höhe (mm)', 'h', 0.1, bounds.h, 0.1));
      if (el.type === 'text') {
        grid.append(num('Schriftgröße (pt)', 'size', 3, 72, 0.5), num('Zeilen (höchstens)', 'lines', 1, 8, 1),
          pick('Schriftart', 'font', [['sans', 'Serifenlos'], ['serif', 'Serif'], ['mono', 'Festbreite']]),
          pick('Ausrichtung', 'align', [['left', 'Links'], ['center', 'Zentriert'], ['right', 'Rechts']]),
          pick('Senkrecht', 'valign', [['top', 'Oben'], ['middle', 'Mitte'], ['bottom', 'Unten']]),
          h('div', { class: 'field' }, h('label', null, 'Darstellung'), check('Fett', 'bold'), check('Kursiv', 'italic'), check('Großbuchstaben', 'upper'), check('Schrift verkleinern, bis der Text passt', 'fit')));
      } else if (el.type === 'barcode') {
        grid.append(h('div', { class: 'field' }, h('label', null, 'Klartext'), check('Inhalt unter den Balken ausgeben', 'showText')), num('Schriftgröße des Klartextes (pt)', 'size', 3, 24, 0.5));
        bcNoteBox = h('div', { class: 'hint' });
        grid.append(h('div', { class: 'field full' }, bcNoteBox));
        updateBcNote();
      } else if (el.type === 'box') {
        grid.append(num('Strichstärke (mm)', 'stroke', 0.1, 3, 0.1));
      }
    }

    // ---- Vorschau zum Anfassen
    function drawCanvas() {
      clear(canvasBox);
      const spec = S(); const l = spec.label;
      // Grundmaßstab: die Vorschau füllt die Breite des Bereichs (sonst müsste man waagerecht scrollen); der Zoom wirkt darauf
      const availW = canvasBox.clientWidth - 32;
      const baseW = availW > 80 ? Math.min(availW, 760) : 520;
      const ppm = clampNum(Math.min(baseW / l.width, 420 / l.height) * ed.zoom, 1, 40);
      const k = ppm / MM_PX;
      const node = labelNode(spec, sampleItem(), { n: 1, count: 1 }, 0, 0, true, (el, n, i) => { n.dataset.idx = String(i); if (i === ed.sel) n.classList.add('sel'); });
      const el = cur();
      if (el) {
        const hs = mmNum(10 / ppm);
        node.append(h('div', { class: 'lbl-handle', title: 'Größe ändern', style: `left:${mmNum(el.x + el.w)}mm;top:${mmNum(el.y + (el.type === 'rule' ? 0 : el.h))}mm;width:${hs}mm;height:${hs}mm` }));
      }
      const stage = h('div', { class: 'lbl-stage', style: `width:${Math.ceil(l.width * ppm)}px;height:${Math.ceil(l.height * ppm)}px` },
        h('div', { class: 'lbl-scale', style: `width:${mmNum(l.width)}mm;height:${mmNum(l.height)}mm;transform:scale(${k});transform-origin:0 0` }, node));
      stage.addEventListener('pointerdown', (e) => startDrag(e, ppm));
      canvasBox.append(stage);
      requestAnimationFrame(() => fitLabelTexts(stage));
    }
    function startDrag(e, ppm) {
      if (e.button !== 0) return;
      canvasBox.focus({ preventScroll: true });
      const onHandle = !!e.target.closest('.lbl-handle');
      const node = e.target.closest('.lbl-el');
      if (!onHandle && !node) { if (ed.sel !== -1) { ed.sel = -1; drawList(); drawProps(); drawCanvas(); } return; }
      e.preventDefault();
      const idx = onHandle ? ed.sel : Number(node.dataset.idx);
      const el = S().elements[idx];
      if (!el) return;
      const mode = onHandle ? 'resize' : 'move';
      if (idx !== ed.sel) { ed.sel = idx; drawList(); drawProps(); drawCanvas(); }
      const o = { x: e.clientX, y: e.clientY, ex: el.x, ey: el.y, ew: el.w, eh: el.h };
      const l = S().label;
      const snap = (v) => mmNum(Math.round(v * 2) / 2);
      const move = (ev) => {
        const dx = (ev.clientX - o.x) / ppm; const dy = (ev.clientY - o.y) / ppm;
        if (mode === 'move') {
          el.x = clampNum(snap(o.ex + dx), 0, mmNum(l.width - el.w));
          el.y = clampNum(snap(o.ey + dy), 0, mmNum(l.height - el.h));
        } else {
          el.w = clampNum(snap(o.ew + dx), 0.5, mmNum(l.width - el.x));
          if (el.type !== 'rule') el.h = clampNum(snap(o.eh + dy), 0.5, mmNum(l.height - el.y));
        }
        ed.dirty = true;
        syncProps(); drawCanvas(); drawSheetSoon();
      };
      const up = () => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up); window.removeEventListener('pointercancel', up); drawList(); };
      window.addEventListener('pointermove', move);
      window.addEventListener('pointerup', up);
      window.addEventListener('pointercancel', up);
    }
    canvasBox.addEventListener('keydown', (e) => {
      const el = cur();
      if (!el || e.target !== canvasBox) return;
      const step = e.shiftKey ? 2 : 0.5; const l = S().label;
      if (e.key === 'ArrowLeft') el.x = clampNum(mmNum(el.x - step), 0, mmNum(l.width - el.w));
      else if (e.key === 'ArrowRight') el.x = clampNum(mmNum(el.x + step), 0, mmNum(l.width - el.w));
      else if (e.key === 'ArrowUp') el.y = clampNum(mmNum(el.y - step), 0, mmNum(l.height - el.h));
      else if (e.key === 'ArrowDown') el.y = clampNum(mmNum(el.y + step), 0, mmNum(l.height - el.h));
      else if (e.key === 'Delete') { e.preventDefault(); removeEl(ed.sel); return; }
      else return;
      e.preventDefault();
      ed.dirty = true; syncProps(); drawCanvas(); drawSheetSoon();
    });

    // ---- Bogen im Überblick
    function drawSheet() {
      clear(sheetBox);
      const s = S();
      if (s.mode === 'roll') return;
      const per = s.grid.cols * s.grid.rows;
      const doc = buildLabelDoc(s, Array.from({ length: per }, () => sampleItem()), { frames: true, onlyFirstPage: true });
      sheetBox.append(h('h3', null, 'Bogen im Überblick'), scaledLabelPreview(doc.node, s.page.width, s.page.height, 300));
    }
    const drawSheetSoon = debounce(drawSheet, 150);

    // ---- Beispiel, Zoom, Aktionen
    const sampleSel = select(LABEL_SAMPLES.map((x, i) => [String(i), x.name]), '0', (v) => { ed.sample = Number(v); drawCanvas(); drawSheet(); updateBcNote(); }, { 'aria-label': 'Beispieldaten' });
    const zoomRow = h('div', { class: 'toolbar' },
      h('label', { class: 'inlinelabel' }, 'Vorschau mit ', sampleSel),
      h('button', { class: 'btn small', type: 'button', 'aria-label': 'Vorschau verkleinern', onclick: () => { ed.zoom = Math.max(0.4, ed.zoom / 1.25); drawCanvas(); } }, '−'),
      h('button', { class: 'btn small', type: 'button', 'aria-label': 'Vorschau vergrößern', onclick: () => { ed.zoom = Math.min(3, ed.zoom * 1.25); drawCanvas(); } }, '+'));
    const save = async () => {
      errBox.textContent = '';
      const name = nameIn.value.trim();
      if (!name) { errBox.textContent = 'Bitte einen Namen angeben.'; nameIn.focus(); window.scrollTo(0, 0); return; }
      try {
        const body = { name, note: noteIn.value.trim(), spec: S() };
        if (ed.id) await api('PUT', '/api/admin/label-layouts/' + ed.id, body); else await api('POST', '/api/admin/label-layouts', body);
        ed.dirty = false;
        toast('Layout gespeichert.');
        done();
      } catch (e) { errBox.textContent = e.message; window.scrollTo(0, 0); }
    };
    const testPrint = () => {
      const s = normalizeLabelSpec(S());
      const per = s.mode === 'roll' ? 2 : Math.min(s.grid.cols * s.grid.rows, 200);
      const items = Array.from({ length: per }, (_, i) => LABEL_SAMPLES[i % LABEL_SAMPLES.length].item);
      printLabelDoc(s, items, { frames: true });
    };
    const cancel = async () => {
      if (ed.dirty && !(await confirmBox('Änderungen verwerfen?', 'Das Layout enthält Änderungen, die noch nicht gespeichert sind.', 'Verwerfen', true))) return;
      done();
    };

    box.append(h('h1', null, ed.id ? 'Layout bearbeiten' : 'Neues Layout'), errBox,
      h('div', { class: 'card' }, h('div', { class: 'form-grid' }, field('Name', nameIn), field('Hinweis (optional)', noteIn))),
      h('div', { class: 'card' }, h('h2', null, 'Papier und Etikett'), settingsBox, infoBox),
      h('div', { class: 'card' }, h('h2', null, 'Gestaltung'),
        h('div', { class: 'lbl-editor' },
          h('div', { class: 'lbl-left' }, zoomRow, canvasBox,
            h('p', { class: 'hint' }, 'Felder anklicken und mit der Maus verschieben (Raster 0,5 mm) oder mit den Pfeiltasten (Umschalt: 2 mm). Der Griff unten rechts ändert die Größe. Die Vorschau zeigt Beispieldaten.'), sheetBox),
          h('div', { class: 'lbl-right' }, listBox, propsBox))),
      h('div', { class: 'toolbar lbl-actions' },
        h('button', { class: 'btn primary', type: 'button', onclick: save }, 'Speichern'),
        h('button', { class: 'btn', type: 'button', title: 'Druckt ein Blatt mit Beispieldaten und Rahmen um jedes Etikett, um Maße und Ausrichtung zu prüfen.', onclick: testPrint }, 'Testdruck'),
        h('button', { class: 'btn', type: 'button', onclick: cancel }, 'Abbrechen')));
    drawSettings(); drawInfo(); drawList(); drawProps(); drawCanvas(); drawSheet();
    // Die Breite des Vorschaubereichs steht erst fest, wenn die Seite eingehängt ist (und ändert sich mit dem Fenster)
    requestAnimationFrame(() => { if (canvasBox.isConnected) drawCanvas(); });
    const onResize = debounce(() => { if (!canvasBox.isConnected) { window.removeEventListener('resize', onResize); return; } drawCanvas(); }, 200);
    window.addEventListener('resize', onResize);
  }

  // ------------------------------------------------------------------ Schulträger: Schulen
  // Farbvorschläge für Schulen: kräftig, mit weißer Schrift lesbar (Kontrast ≥ 4,5 : 1), angelehnt an die Stadtfarben Blau–Grün und das rote Stadttor
  const SCHOOL_COLORS = [['#1f6fd1', 'Havelblau'], ['#1d8a4b', 'Altstadtgrün'], ['#c8372d', 'Stadttor-Rot'], ['#d2550f', 'Orange'], ['#7a43c9', 'Lila'],
    ['#0e7f8c', 'Türkis'], ['#c0306f', 'Beere'], ['#5b6b14', 'Oliv'], ['#334155', 'Schiefer']];
  // Logo für eine Schule vorbereiten: höchstens 480 Pixel an der längsten Seite, PNG (mit Transparenz); zu groß -> WebP, notfalls JPEG
  async function prepareLogo(file) {
    if (!file || !/^image\/(jpeg|png|webp|gif)$/.test(file.type)) throw new Error('Bitte ein Bild im Format PNG, JPEG, WebP oder GIF wählen (keine SVG-Dateien).');
    if (file.size > 12 * 1024 * 1024) throw new Error('Die Bilddatei ist zu groß (höchstens 12 MB).');
    const img = await loadImageEl(await blobToDataUrl(file));
    const sc = Math.min(1, 480 / Math.max(img.naturalWidth, img.naturalHeight));
    const c = document.createElement('canvas');
    c.width = Math.max(16, Math.round(img.naturalWidth * sc)); c.height = Math.max(16, Math.round(img.naturalHeight * sc));
    c.getContext('2d').drawImage(img, 0, 0, c.width, c.height);
    const limit = 250 * 1024 * 4 / 3; // Länge des Base64-Textes für 250 KB
    for (const [type, q] of [['image/png'], ['image/webp', 0.9], ['image/jpeg', 0.85], ['image/jpeg', 0.7]]) {
      const url = c.toDataURL(type, q);
      if (url.startsWith('data:' + type) && url.length < limit) return url;
    }
    throw new Error('Das Logo ist auch verkleinert noch zu groß. Bitte eine einfachere Grafik wählen.');
  }
  function tenantDialog(t, onSaved) {
    const isNew = !t;
    const v = t || { loanDays: {}, maxRenewals: 2, maxLoansPerUser: 10, active: true };
    const f = {
      id: h('input', { type: 'text', maxlength: '39', value: v.id || '', readOnly: !isNew }),
      name: h('input', { type: 'text', maxlength: '120', value: v.name || '' }),
      shortName: h('input', { type: 'text', maxlength: '40', value: v.shortName || '' }),
      adUserOu: h('input', { type: 'text', maxlength: '500', value: v.adUserOu || '', placeholder: 'OU=Schule1,OU=Schulen,DC=schule,DC=example' }),
      adTeacherGroup: h('input', { type: 'text', maxlength: '500', value: v.adTeacherGroup || '', placeholder: 'CN=Lehrer-Schule1,OU=Gruppen,DC=schule,DC=example' }),
      adTeacherOu: h('input', { type: 'text', maxlength: '500', value: v.adTeacherOu || '', placeholder: 'optional: OU=Lehrer,OU=Schule1,…' }),
      maxRenewals: h('input', { type: 'number', min: '0', max: '20', value: String(v.maxRenewals) }),
      maxLoansPerUser: h('input', { type: 'number', min: '1', max: '200', value: String(v.maxLoansPerUser) }),
      active: h('input', { type: 'checkbox', checked: v.active !== false }),
    };
    // Erscheinungsbild: Akzentfarbe (Vorschläge oder frei) und Logo; die Vorschau zeigt, wie der Name der Schule in der Kopfzeile aussieht
    let color = HEX.test(v.brandColor || '') ? v.brandColor.toLowerCase() : '';
    const picker = h('input', { type: 'color', value: color || '#1f6fd1', 'aria-label': 'Eigene Farbe wählen' });
    const preview = h('span', { class: 'school-pill demo' });
    const swatchBox = h('div', { class: 'swatches', role: 'group', 'aria-label': 'Farbvorschläge' });
    const drawColor = () => {
      fill(preview, v.logo ? schoolLogo({ id: v.id, logo: v.logo }) : null, h('span', { class: 'sp-name' }, f.name.value || f.shortName.value || 'Name der Schule'));
      preview.style.cssText = color ? `--school:${color};--school-ink:${inkFor(color)}` : '';
      swatchBox.querySelectorAll('button[data-c]').forEach((b) => b.setAttribute('aria-pressed', b.dataset.c === color ? 'true' : 'false'));
    };
    SCHOOL_COLORS.forEach(([c, label]) => {
      const b = h('button', { type: 'button', class: 'swatch', 'data-c': c, title: label, 'aria-label': label, onclick: () => { color = c; picker.value = c; drawColor(); } });
      b.style.background = c;
      swatchBox.append(b);
    });
    swatchBox.append(h('button', { type: 'button', class: 'btn small ghost', onclick: () => { color = ''; drawColor(); } }, 'Standard'));
    picker.addEventListener('input', () => { color = picker.value.toLowerCase(); drawColor(); });
    f.name.addEventListener('input', drawColor); f.shortName.addEventListener('input', drawColor);
    const logoBox = h('div', { class: 'logo-edit' });
    const drawLogo = () => {
      const fileIn = h('input', { type: 'file', accept: 'image/png,image/jpeg,image/webp,image/gif', hidden: true });
      fileIn.addEventListener('change', async () => {
        const file = fileIn.files[0]; fileIn.value = '';
        if (!file) return;
        try {
          const data = await prepareLogo(file);
          const r = await api('POST', `/api/admin/tenants/${encodeURIComponent(v.id)}/logo`, { data });
          v.logo = r.logo; toast('Logo gespeichert.'); drawLogo(); drawColor(); logoChanged = true;
        } catch (e) { toast(e.message, true); }
      });
      fill(logoBox, 
        v.logo ? h('span', { class: 'logo-prev' }, schoolLogo({ id: v.id, logo: v.logo })) : h('span', { class: 'logo-prev empty' }, 'kein Logo'),
        h('button', { class: 'btn small', type: 'button', onclick: () => fileIn.click() }, v.logo ? 'Anderes Logo …' : 'Logo hochladen …'),
        v.logo ? h('button', { class: 'btn small danger', type: 'button', onclick: async () => {
          try { await api('DELETE', `/api/admin/tenants/${encodeURIComponent(v.id)}/logo`, {}); v.logo = null; toast('Logo entfernt.'); drawLogo(); drawColor(); logoChanged = true; } catch (e) { toast(e.message, true); }
        } }, 'Entfernen') : null,
        fileIn);
    };
    let logoChanged = false;
    if (!isNew) drawLogo();
    drawColor();
    // Leihfristen: Standard ist die Leihfrist der Grundart; hier nur Abweichungen dieser Schule (leer = Standard)
    const own = v.loanDays || {};
    const dayRows = ((state.me && state.me.kinds) || []).map((k) => ({ k, el: h('input', { type: 'number', min: '1', max: '365', value: own[k.key] ? String(own[k.key]) : '', placeholder: String(k.loanDays || ''), 'aria-label': `Leihfrist ${k.labelPl} (Tage)` }) }));
    // Altersstufen der Schule: bestimmen die altersgerechte Darstellung (Schrift, Formen, Anrede, Filter) beim Stöbern
    const ageChecks = AGE_GROUPS.map((g) => ({ key: g.key, el: h('input', { type: 'checkbox', checked: Array.isArray(v.ageGroups) && v.ageGroups.includes(g.key) }), g }));
    // Netze der Schule für „Stöbern ohne Anmeldung“ (ab 16.5): eine Adresse oder ein Netz je Zeile; der Server prüft und vereinheitlicht
    const netsIn = h('textarea', { rows: '3', maxlength: '1100', class: 'mono', spellcheck: 'false', 'aria-label': 'Netze der Schule', placeholder: '10.20.0.0/16\n2001:db8:5::/48',
      value: (Array.isArray(v.guestSubnets) ? v.guestSubnets : []).join('\n') });
    const guestState = isNew ? null : h('div', { class: 'guest-state' },
      v.guestBrowse ? badge('von der Schule eingeschaltet', 'ok') : badge('von der Schule nicht eingeschaltet'), ' ',
      badge(`${Number(v.guestGroups || 0)} ${Number(v.guestGroups) === 1 ? 'Gruppe' : 'Gruppen'} freigegeben`, Number(v.guestGroups) ? 'ok' : ''));
    modal({
      title: isNew ? 'Neue Schule anlegen' : 'Schule bearbeiten', wide: true,
      onClose: () => { if (logoChanged) onSaved(); },
      body: h('div', { class: 'form-grid' },
        field('Kürzel (ID)', f.id, isNew ? 'Nur Kleinbuchstaben, Ziffern, Bindestrich – später nicht änderbar.' : null), field('Kurzname', f.shortName),
        field('Name der Schule', f.name, null, 'full'),
        dnField('AD-OU der Schule', f.adUserOu, 'Alle Konten unter dieser OU gehören zu dieser Schule (Mandant).', 'ou', 'full'),
        dnField('AD-Gruppe der Lehrkräfte', f.adTeacherGroup, 'Mitglieder (auch verschachtelt) erhalten Verwaltungsrechte für diese Schule.', 'group', 'full'),
        dnField('oder: AD-OU der Lehrkräfte', f.adTeacherOu, null, 'ou', 'full'),
        field('Verlängerungen (max.)', f.maxRenewals),
        field('Max. Ausleihen je Person', f.maxLoansPerUser),
        h('div', { class: 'field' }, h('label', null, 'Status'), h('label', { class: 'check' }, f.active, 'Schule ist aktiv')),
        h('fieldset', { class: 'field full kinddays' }, h('legend', null, 'Leihfristen dieser Schule'),
          h('div', { class: 'hint' }, 'Leer = Leihfrist der Grundart (grau vorgeschlagen, für alle Schulen gleich, einstellbar unter „Grundarten“). Eine Kategorie der Schule kann die Frist zusätzlich überschreiben.'),
          h('div', { class: 'kd-grid' }, dayRows.map((r) => h('label', { class: 'kd-row' }, h('span', { class: 'kd-kind' }, `${r.k.icon} ${r.k.labelPl}`), r.el, h('span', { class: 'muted' }, 'Tage'))))),
        h('fieldset', { class: 'field full brandset' }, h('legend', null, 'Erscheinungsbild in S.A.M.'),
          h('div', { class: 'brandrow' }, h('span', { class: 'lbl-sm' }, 'Farbe'), swatchBox, h('label', { class: 'inlinelabel' }, picker, 'eigene')),
          h('div', { class: 'brandrow' }, h('span', { class: 'lbl-sm' }, 'Vorschau'), preview),
          h('div', { class: 'brandrow' }, h('span', { class: 'lbl-sm' }, 'Logo'), isNew ? h('span', { class: 'hint' }, 'Das Logo laden Sie nach dem Anlegen hoch (Schule bearbeiten).') : logoBox),
          h('div', { class: 'hint' }, 'Farbe und Logo sehen alle Personen dieser Schule in der Kopfzeile und beim Stöbern. Logo: PNG, JPEG, WebP oder GIF; große Bilder werden verkleinert.')),
        h('fieldset', { class: 'field full ageset' }, h('legend', null, 'Altersstufen der Schule'),
          h('div', { class: 'age-checks' }, ageChecks.map((a) => h('label', { class: 'check age-check' }, a.el,
            h('span', null, h('span', { 'aria-hidden': 'true' }, a.g.icon + ' '), h('strong', null, a.g.label), h('span', { class: 'sub' }, a.g.grades))))),
          h('div', { class: 'hint' }, 'Danach richtet sich die Darstellung beim Stöbern: Grundschule verspielt mit großer Schrift, Oberschule bunt, Oberstufe sachlich mit „Sie“. Bei mehreren Stufen (z. B. Gymnasium mit Klasse 7–13) wählt jede Person ihre Darstellung selbst. Ohne Auswahl gilt die Darstellung der Oberschule.')),
        h('fieldset', { class: 'field full guestset' }, h('legend', null, 'Stöbern ohne Anmeldung – Netze der Schule'),
          netsIn,
          h('div', { class: 'hint' }, 'Je Zeile eine Adresse oder ein Netz (z. B. 10.20.0.0/16), höchstens 20. Geräte aus diesen Netzen können ohne Anmeldung im Bestand dieser Schule stöbern – wenn die Bibliotheksadmins der Schule es einschalten und Gruppen dafür freigeben. Leer = nicht möglich. Die Netze verschiedener Schulen dürfen sich nicht überschneiden.'),
          guestState)),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Speichern', kind: 'primary',
        onClick: async (x) => {
          const p = {};
          for (const [k, el] of Object.entries(f)) p[k] = el.type === 'checkbox' ? el.checked : (el.type === 'number' ? Number(el.value) : el.value);
          p.brandColor = color;
          p.ageGroups = ageChecks.filter((a) => a.el.checked).map((a) => a.key);
          p.guestSubnets = netsIn.value.split(/[\s,;]+/).map((x) => x.trim()).filter(Boolean);
          p.loanDays = {};
          for (const r of dayRows) { const n = r.el.value.trim(); if (n !== '' && Number(n) !== Number(r.k.loanDays)) p.loanDays[r.k.key] = Number(n); }
          if (isNew) await api('POST', '/api/admin/tenants', p); else await api('PUT', '/api/admin/tenants/' + encodeURIComponent(v.id), p);
          logoChanged = false;
          toast('Gespeichert.'); x.close(); onSaved();
        },
      }],
    });
  }

  async function viewTenants(box) {
    const [d, stats, sync] = await Promise.all([api('GET', '/api/admin/tenants'), api('GET', '/api/admin/stats'), api('GET', '/api/admin/sync')]);
    const reload = async () => { try { const me = await api('GET', '/api/me'); me.csrf = state.me.csrf; state.me = me; } catch { /* ignorieren */ } applySchoolTheme(state.me.school); renderShell(); renderRoute(); };
    const statById = Object.fromEntries(stats.tenants.map((s) => [s.id, s]));
    box.append(h('h1', null, 'Schulen (Mandanten)'),
      h('div', { class: 'toolbar' }, h('button', { class: 'btn primary', type: 'button', onclick: () => tenantDialog(null, reload) }, '+ Neue Schule')));
    if (!d.tenants.length) box.append(h('div', { class: 'card' }, emptyBox('Noch keine Schule angelegt. Legen Sie zuerst eine Schule mit ihrer AD-OU an.')));
    else box.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
      h('thead', null, h('tr', null, h('th', null, 'Schule'), h('th', null, 'AD-OU'), h('th', null, 'Medien'), h('th', null, 'Ausgeliehen'), h('th', null, 'Konten (Lehrkräfte)'), h('th', null, ''))),
      h('tbody', null, d.tenants.map((t) => { const s = statById[t.id] || {}; return h('tr', null,
        h('td', null, h('div', { class: 'media' }, h('span', { class: 'school-dot' + (t.brandColor ? '' : ' none'), title: t.brandColor ? 'Farbe ' + t.brandColor : 'Standardfarbe' }, schoolLogo({ id: t.id, logo: t.logo }, 'tiny')),
          h('div', null, h('strong', null, t.name), h('span', { class: 'sub mono' }, t.id), t.active ? null : badge('inaktiv', 'bad'),
            Array.isArray(t.guestSubnets) && t.guestSubnets.length ? [' ', h('span', { class: 'badge' + (t.guestBrowse ? ' info' : ''), title: 'Stöbern ohne Anmeldung – Netze: ' + t.guestSubnets.join(', ') }, t.guestBrowse ? '🌐 ohne Anmeldung an' : '🌐 ohne Anmeldung aus')] : null,
            ageGroupsOf(t).length ? h('div', { class: 'age-badges' }, ageGroupsOf(t).map((g) => h('span', { class: 'age-badge', 'data-age': g.key, title: `${g.label} (${g.grades})` }, g.short))) : null))),
        h('td', { class: 'mono' }, t.adUserOu || '–'),
        h('td', null, String(s.items ?? 0)), h('td', null, String(s.loaned ?? 0), s.overdue ? ' ' : null, s.overdue ? badge(s.overdue + ' überfällig', 'bad') : null),
        h('td', null, `${s.users ?? 0} (${s.teachers ?? 0})`),
        h('td', { class: 'actions' }, h('button', { class: 'btn small', type: 'button', onclick: () => tenantDialog(t, reload) }, 'Bearbeiten'))); })))));
    const status = h('p', null);
    const drawStatus = (s) => { fill(status, `Letzter Abgleich: ${s.lastEnd ? fmtDateTime(s.lastEnd) : 'noch nie'} – ${s.running ? 'läuft …' : (s.message || '')}`); };
    drawStatus(sync);
    box.append(h('h2', null, 'Benutzer aus dem Active Directory'),
      h('div', { class: 'card' },
        h('p', null, sync.mode === 'AD' ? 'Die Konten der Schulen werden regelmäßig automatisch aus dem AD abgeglichen: neue Konten werden angelegt, ausgeschiedene deaktiviert und – wenn sie keine Medien mehr ausgeliehen haben – nach einer Frist gelöscht. Konten mit Ausleihen bleiben erhalten und erscheinen in der Statistik.' : 'Es ist kein Active Directory eingerichtet: Es gibt nichts abzugleichen. Konten legen Sie unter „Benutzerkonten“ als lokale Konten an. Lokale Konten bleiben auch mit AD vom Abgleich unberührt.'), status,
        h('button', { class: 'btn', type: 'button', onclick: async (ev) => {
          const b = ev.currentTarget; b.disabled = true;
          try { await api('POST', '/api/admin/sync', {}); toast('AD-Abgleich gestartet.'); for (let i = 0; i < 90; i++) { await new Promise((r) => setTimeout(r, 2000)); const s = await api('GET', '/api/admin/sync'); drawStatus(s); if (!s.running) break; } } catch (e) { toast(e.message, true); } finally { b.disabled = false; }
        } }, 'Jetzt abgleichen')));
  }

  // ------------------------------------------------------------------ Schulträger: Einstellungen und Datenquellen
  // Alle Einstellungen stellen Sie in der Oberfläche ein: der Server speichert sie in der Datenbank (Tabelle app_settings); es gibt keine
  // Konfigurationsdatei. Zwei Seiten teilen sich den Aufbau: „Einstellungen“ und „Datenquellen“
  // (Katalogquellen inkl. Z39.50, Abrufpausen, Cover und Bildquellen). Gesendet werden nur Änderungen.
  const SETTING_SOURCE = { ui: ['vom Standard abweichend', 'warn'], standard: ['Standardwert', ''] };
  const SRC_PROTOCOLS = { SRU: 'SRU', Z3950: 'Z39.50', OpenLibrary: 'Open Library', GoogleBooks: 'Google Books' };
  const SRC_BLANK = {
    SRU: { Protocol: 'SRU', Url: '', Version: '1.1', RecordSchema: 'marcxml', Dialect: 'generic', Enabled: true, Types: [] },
    Z3950: { Protocol: 'Z3950', Host: '', Port: 210, Database: '', RecordSyntax: 'usmarc', Encoding: 'auto', ElementSet: 'F', Enabled: true, Types: [] },
    OpenLibrary: { Protocol: 'OpenLibrary', Id: 'openlibrary', Label: 'Open Library', Enabled: true, Types: ['book'] },
    GoogleBooks: { Protocol: 'GoogleBooks', Id: 'googlebooks', Label: 'Google Books', Enabled: true, Types: ['book', 'magazine'] },
  };
  // Suchfelder einer Quelle: SRU-Indexnamen (Index) bzw. Z39.50-Use-Attribute (Attribute)
  const SRC_FIELD_KEYS = [['isbn', 'ISBN'], ['issn', 'ISSN'], ['ean', 'EAN / Barcode'], ['title', 'Titel'], ['author', 'Autor / Interpret'], ['any', 'Freitext']];
  const srcTarget = (s) => (s.Protocol === 'SRU' ? s.Url : s.Protocol === 'Z3950' ? `${s.Host}:${s.Port ?? 210} · Datenbank ${s.Database}` : s.Protocol === 'GoogleBooks' ? 'Google Books (Programmierschnittstelle)' : 'openlibrary.org');
  const describeSourceTest = (r) => (r.ok
    ? `Verbindung steht (${r.ms} ms): ${plural(r.total, 'Treffer', 'Treffer')}${r.first ? `, erster: „${r.first.title || 'ohne Titel'}“${r.first.creator ? ' von ' + r.first.creator : ''}` : ''}.`
    : `Fehlgeschlagen nach ${r.ms} ms: ${r.message}`);

  // Dialog einer Katalogquelle (neu oder bearbeiten); onSave bekommt die geprüfte Quelle
  function sourceDialog(d, src, isNew, otherIds, onSave) {
    const v = JSON.parse(JSON.stringify(src));
    const proto = v.Protocol;
    const f = {
      Id: h('input', { type: 'text', class: 'mono', maxlength: '30', value: v.Id || '', readOnly: !isNew, placeholder: 'z. B. ub-potsdam', autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false' }),
      Label: h('input', { type: 'text', maxlength: '80', value: v.Label || '', placeholder: 'z. B. Universitätsbibliothek Potsdam (SRU)' }),
      Enabled: h('input', { type: 'checkbox', checked: v.Enabled !== false }),
      MaxRecords: h('input', { type: 'number', min: '1', max: '25', value: v.MaxRecords ?? '', placeholder: 'Standard', class: 'num-in' }),
    };
    const typeBoxes = d.kinds.map((k) => ({ key: k.key, label: k.label, cb: h('input', { type: 'checkbox', checked: !(v.Types || []).length || v.Types.includes(k.key) }) }));
    let extra = [];
    if (proto === 'SRU') {
      f.Url = h('input', { type: 'text', value: v.Url || '', placeholder: 'https://sru.example.org/katalog', spellcheck: 'false', autocomplete: 'off' });
      f.Version = select([['1.1', '1.1'], ['1.2', '1.2'], ['2.0', '2.0']], v.Version || '1.1');
      f.RecordSchema = h('input', { type: 'text', class: 'mono', maxlength: '60', value: v.RecordSchema || 'marcxml', spellcheck: 'false' });
      f.Dialect = select(d.dialects.map((x) => [x, x]), v.Dialect || 'generic', () => drawIndexHints());
      f.RecordSyntax = select([['', 'MARC 21 (Standard)'], ['unimarc', 'UNIMARC']], v.RecordSyntax === 'unimarc' ? 'unimarc' : '');
      f.Idx = Object.fromEntries(SRC_FIELD_KEYS.map(([k]) => [k, h('input', { type: 'text', class: 'mono', maxlength: '60', value: (v.Indexes || {})[k] || '', autocomplete: 'off', spellcheck: 'false' })]));
      const drawIndexHints = () => SRC_FIELD_KEYS.forEach(([k]) => f.Idx[k].setAttribute('placeholder', (d.cqlDialects[f.Dialect.value] || {})[k] || ''));
      extra = [
        field('Adresse des SRU-Dienstes (URL)', f.Url, 'Beginnt mit https:// (oder http://), ohne Zugangsdaten.', 'full'),
        field('SRU-Version', f.Version, 'Meist 1.1 oder 1.2.'),
        field('Dialekt (Suchfelder)', f.Dialect, 'Welche Indexnamen der Dienst für ISBN, Titel usw. versteht: dnb und zdb (Deutsche Nationalbibliothek), k10plus (GBV/SWB), generic (Standardnamen, z. B. bath.isbn).'),
        field('Datensatzformat (recordSchema)', f.RecordSchema, 'z. B. marcxml oder MARC21-xml – siehe Beschreibung des Dienstes.'),
        field('Satzsyntax', f.RecordSyntax, 'Fast alle Dienste liefern MARC 21; UNIMARC nur, wenn der Dienst es ausdrücklich verlangt.'),
        h('details', { class: 'field full src-adv' }, h('summary', null, 'Indexnamen abweichend vom Dialekt (selten nötig)'),
          h('div', { class: 'form-grid' }, SRC_FIELD_KEYS.map(([k, lbl]) => field(lbl, f.Idx[k], 'Leer = Name des Dialekts (grau angezeigt).')))),
      ];
      drawIndexHints();
    } else if (proto === 'Z3950') {
      f.Host = h('input', { type: 'text', value: v.Host || '', placeholder: 'z3950.example.org', spellcheck: 'false', autocomplete: 'off', autocapitalize: 'off' });
      f.Port = h('input', { type: 'number', min: '1', max: '65535', value: String(v.Port ?? 210), class: 'num-in' });
      f.Database = h('input', { type: 'text', maxlength: '100', value: v.Database || '', placeholder: 'z. B. k10plus', spellcheck: 'false', autocomplete: 'off' });
      f.RecordSyntax = select([['usmarc', 'MARC 21 (usmarc)'], ['unimarc', 'UNIMARC']], v.RecordSyntax === 'unimarc' ? 'unimarc' : 'usmarc');
      f.Encoding = select([['auto', 'automatisch erkennen'], ['utf-8', 'UTF-8'], ['iso-8859-1', 'ISO 8859-1 (Latin-1)']], v.Encoding || 'auto');
      f.ElementSet = h('input', { type: 'text', class: 'mono', maxlength: '10', value: v.ElementSet || 'F', spellcheck: 'false' });
      f.Attr = Object.fromEntries(SRC_FIELD_KEYS.map(([k]) => [k, h('input', { type: 'number', min: '1', max: '99999', value: (v.Attributes || {})[k] ?? '', placeholder: String(d.z3950Defaults[k] || ''), class: 'num-in' })]));
      extra = [
        field('Server (Host)', f.Host, 'Nur der Name, ohne http:// und ohne Port.'),
        field('Port', f.Port, 'Üblich: 210; viele Server nutzen andere Ports (z. B. 20012).'),
        field('Datenbankname', f.Database, 'Steht in der Beschreibung des Z39.50-Servers (z. B. „Voyager“, „k10plus“).'),
        field('Satzsyntax', f.RecordSyntax, 'MARC 21 oder UNIMARC, je nach Server.'),
        field('Zeichensatz', f.Encoding, 'Bei Umlauten, die falsch erscheinen, UTF-8 oder ISO 8859-1 festlegen.'),
        field('Elementsatz', f.ElementSet, 'F = vollständiger Satz (Standard); B = Kurzsatz. Nur ändern, wenn der Server es verlangt.'),
        h('details', { class: 'field full src-adv' }, h('summary', null, 'Use-Attribute der Suchfelder (selten nötig)'),
          h('p', { class: 'hint' }, 'Bib-1-Use-Attribute, mit denen der Server die Suchfelder erkennt. Leer = Standardwert (grau angezeigt): ISBN 7, ISSN 8, EAN 1007, Titel 4, Autor 1003, Freitext 1016.'),
          h('div', { class: 'form-grid' }, SRC_FIELD_KEYS.map(([k, lbl]) => field(lbl, f.Attr[k])))),
      ];
    } else {
      extra = [h('div', { class: 'field full' }, h('p', { class: 'hint' }, `${SRC_PROTOCOLS[proto]} braucht keine weiteren Angaben (freie Schnittstelle).` + (proto === 'GoogleBooks' ? ' Einen eigenen Zugangsschlüssel tragen Sie unter „Titelbilder“ ein; ohne Schlüssel gilt das knappe gemeinsame Kontingent von Google.' : '')))];
    }
    const collect = () => {
      const o = { Id: f.Id.value.trim().toLowerCase(), Label: f.Label.value.trim(), Protocol: proto, Enabled: f.Enabled.checked };
      const chosen = typeBoxes.filter((t) => t.cb.checked).map((t) => t.key);
      o.Types = chosen.length === typeBoxes.length ? [] : chosen;
      if (f.MaxRecords.value !== '') o.MaxRecords = Number(f.MaxRecords.value);
      if (proto === 'SRU') {
        Object.assign(o, { Url: f.Url.value.trim(), Version: f.Version.value, RecordSchema: f.RecordSchema.value.trim(), Dialect: f.Dialect.value });
        if (f.RecordSyntax.value) o.RecordSyntax = f.RecordSyntax.value;
        const ix = {};
        for (const [k] of SRC_FIELD_KEYS) { const x = f.Idx[k].value.trim(); if (x) ix[k] = x; }
        if (Object.keys(ix).length) o.Indexes = ix;
      } else if (proto === 'Z3950') {
        Object.assign(o, { Host: f.Host.value.trim(), Port: f.Port.value === '' ? 210 : Number(f.Port.value), Database: f.Database.value.trim(), RecordSyntax: f.RecordSyntax.value, Encoding: f.Encoding.value, ElementSet: f.ElementSet.value.trim() || 'F' });
        const at = {};
        for (const [k] of SRC_FIELD_KEYS) { const x = f.Attr[k].value.trim(); if (x !== '') at[k] = Number(x); }
        if (Object.keys(at).length) o.Attributes = at;
      }
      return o;
    };
    const q = h('input', { type: 'text', maxlength: '100', placeholder: 'Suchbegriff oder ISBN – leer: „Goethe Faust“', autocomplete: 'off' });
    const out = h('div', { class: 'src-test-out', 'aria-live': 'polite' });
    const testBtn = h('button', { class: 'btn', type: 'button' }, 'Verbindung testen');
    testBtn.addEventListener('click', async () => {
      const o = collect();
      if (!o.Id) o.Id = 'test';
      if (!o.Label) o.Label = 'Test';
      testBtn.disabled = true;
      fill(out, h('p', { class: 'muted' }, 'Die Quelle wird abgefragt …'));
      try { const r = await api('POST', '/api/admin/sources/test', { source: o, query: q.value.trim() }); fill(out, h('div', { class: 'notice ' + (r.ok ? 'ok' : 'warn') }, describeSourceTest(r))); }
      catch (e) { fill(out, h('div', { class: 'notice warn' }, e.message)); }
      finally { testBtn.disabled = false; }
    });
    modal({
      title: isNew ? `Neue Quelle: ${SRC_PROTOCOLS[proto]}` : `Quelle „${v.Label}“ bearbeiten`, wide: true,
      body: h('div', { class: 'form-grid' },
        field('Bezeichnung', f.Label, 'So erscheint die Quelle in der Katalogsuche.'),
        field('Kennung', f.Id, isNew ? 'Kurz und eindeutig: Kleinbuchstaben, Ziffern, Minus, Unterstrich. Steht später in Katalogsätzen und im Protokoll und lässt sich dann nicht mehr ändern.' : 'Fest; steht in Katalogsätzen und im Protokoll.'),
        ...extra,
        h('div', { class: 'field full' }, h('label', null, 'Gilt für diese Grundarten'),
          h('div', { class: 'set-multi' }, typeBoxes.map((t) => h('label', { class: 'check' }, t.cb, t.label))),
          h('div', { class: 'hint' }, 'Nur dort wird die Quelle befragt (die Sammelsuche fragt je Grundart die passenden Quellen der Reihe nach).')),
        field('Höchstzahl Treffer', f.MaxRecords, 'Leer = allgemeine Einstellung unter „Abruf von Katalogdaten“; höchstens 25.'),
        h('div', { class: 'field' }, h('label', null, 'Status'), h('label', { class: 'check' }, f.Enabled, 'Quelle wird befragt')),
        h('div', { class: 'field full src-test' }, h('label', null, 'Verbindung testen'), h('div', { class: 'src-test-row' }, q, testBtn), out,
          h('div', { class: 'hint' }, 'Fragt die Quelle mit den Angaben oben ab (auch ungespeichert) und zeigt den ersten Treffer. Es wird nichts gespeichert; der Test steht im Protokoll.'))),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Übernehmen', kind: 'primary',
        onClick: async (x) => {
          const o = collect();
          if (!o.Label) throw new Error('Bitte eine Bezeichnung angeben.');
          if (!/^[a-z0-9][a-z0-9_-]{0,29}$/.test(o.Id)) throw new Error('Die Kennung darf nur Kleinbuchstaben, Ziffern, Minus und Unterstrich enthalten (höchstens 30 Zeichen).');
          if (otherIds.includes(o.Id)) throw new Error(`Die Kennung „${o.Id}“ gibt es schon.`);
          if (!typeBoxes.some((t) => t.cb.checked)) throw new Error('Bitte mindestens eine Grundart wählen.');
          if (proto === 'SRU' && !/^https?:\/\/\S+$/i.test(o.Url)) throw new Error('Die Adresse muss mit https:// oder http:// beginnen.');
          if (proto === 'Z3950' && (!o.Host || !o.Database)) throw new Error('Bitte Server und Datenbankname angeben.');
          onSave(o);
          x.close();
        },
      }],
    });
  }

  // Liste der Katalogquellen (Reihenfolge = Reihenfolge der Abfrage)
  function sourcesEditor(f, mark, d) {
    let list = (f.value || []).map((s) => JSON.parse(JSON.stringify(s)));
    const wrap = h('div', { class: 'src-editor' });
    const kindText = (s) => ((s.Types || []).length ? s.Types.map((k) => (d.kinds.find((x) => x.key === k) || { label: k }).label).join(', ') : 'alle');
    const changed = () => { mark(list.map((s) => JSON.parse(JSON.stringify(s)))); draw(); };
    const move = (i, by) => { const j = i + by; if (j < 0 || j >= list.length) return; [list[i], list[j]] = [list[j], list[i]]; changed(); };
    const quickTest = async (s, btn) => {
      btn.disabled = true;
      try { const r = await api('POST', '/api/admin/sources/test', { source: s, query: '' }); toast(`${s.Label}: ${describeSourceTest(r)}`, !r.ok); } catch (e) { toast(e.message, true); } finally { btn.disabled = false; }
    };
    const edit = (i, isNew, src) => sourceDialog(d, src, isNew, list.filter((_, k) => k !== i).map((s) => s.Id), (o) => { if (isNew) list.push(o); else list[i] = o; changed(); });
    const draw = () => {
      fill(wrap,
        list.length ? h('div', { class: 'table-wrap flat' }, h('table', { class: 'data src-table' },
          h('thead', null, h('tr', null, h('th', null, 'Reihenfolge'), h('th', null, 'Quelle'), h('th', null, 'Ziel'), h('th', null, 'Grundarten'), h('th', null, 'Aktiv'), h('th', null, ''))),
          h('tbody', null, list.map((s, i) => {
            const en = h('input', { type: 'checkbox', checked: s.Enabled !== false, 'aria-label': `${s.Label} abfragen` });
            en.addEventListener('change', () => { s.Enabled = en.checked; changed(); });
            const testBtn = h('button', { class: 'btn small', type: 'button', onclick: () => quickTest(s, testBtn) }, 'Testen');
            return h('tr', { class: s.Enabled === false ? 'off' : '' },
              h('td', { class: 'src-order' },
                h('button', { class: 'btn small ghost', type: 'button', disabled: i === 0, 'aria-label': 'nach oben', onclick: () => move(i, -1) }, '↑'),
                h('button', { class: 'btn small ghost', type: 'button', disabled: i === list.length - 1, 'aria-label': 'nach unten', onclick: () => move(i, 1) }, '↓')),
              h('td', null, h('strong', null, s.Label), ' ', badge(SRC_PROTOCOLS[s.Protocol] || s.Protocol, s.Protocol === 'Z3950' ? 'warn' : ''), h('div', { class: 'hint mono' }, s.Id)),
              h('td', { class: 'mono src-target' }, srcTarget(s)),
              h('td', null, kindText(s)),
              h('td', null, en),
              h('td', { class: 'actions' }, testBtn, ' ',
                h('button', { class: 'btn small', type: 'button', onclick: () => edit(i, false, s) }, 'Bearbeiten'), ' ',
                h('button', { class: 'btn small danger', type: 'button', onclick: async () => { if (await confirmBox('Quelle entfernen?', `„${s.Label}“ wird aus der Liste entfernt. Bereits übernommene Katalogdaten bleiben erhalten.`, 'Entfernen', true)) { list.splice(i, 1); changed(); } } }, 'Entfernen')));
          }))))
          : h('p', { class: 'muted' }, 'Keine Quelle eingerichtet – ohne Quelle lassen sich keine Katalogdaten abrufen.'),
        h('div', { class: 'src-add' }, h('span', { class: 'muted' }, 'Quelle hinzufügen:'),
          Object.keys(SRC_PROTOCOLS).map((p) => h('button', { class: 'btn small', type: 'button', onclick: () => edit(list.length, true, SRC_BLANK[p]) }, '+ ' + SRC_PROTOCOLS[p]))));
    };
    draw();
    return wrap;
  }

  // Domänencontroller (Fail-Over, ab 19.0): geordnete Liste, Verbindungstest je Server, Zustand und letzte Ereignisse
  const AD_TLS = [['', 'gemeinsam'], ['Ssl', 'LDAPS'], ['StartTls', 'STARTTLS'], ['None', 'unverschlüsselt']];
  const AD_STATE = { ok: ['erreichbar', 'ok'], down: ['ausgefallen – wird übersprungen', 'bad'], error: ['zuletzt Fehler', 'warn'], unknown: ['noch nicht benutzt', ''] };
  const AD_EVENT = { 'ad.server.down': 'nicht erreichbar', 'ad.server.up': 'wieder erreichbar', 'ad.server.switch': 'gewechselt auf', 'ad.server.test': 'Verbindungstest', 'ad.server.reset': 'Ausfälle zurückgesetzt', 'ad.server.all_down': 'kein Domänencontroller erreichbar', 'ad.server.recovered': 'Active Directory wieder erreichbar', 'ad.server.config': 'Einrichtung fehlerhaft' };
  function adServersEditor(f, mark, shared) {
    let list = (f.value || []).map((s) => ({ host: s.host || '', port: s.port ?? '', tls: s.tls || '' }));
    const wrap = h('div', { class: 'src-editor ad-servers' });
    const status = h('div', { class: 'ad-status' });
    const out = () => list.filter((s) => s.host.trim()).map((s) => ({ Host: s.host.trim(), Port: s.port === '' || s.port === null ? 0 : Number(s.port), Tls: s.tls }));
    const changed = () => mark(out());
    const move = (i, by) => { const j = i + by; if (j < 0 || j >= list.length) return; [list[i], list[j]] = [list[j], list[i]]; changed(); draw(); };
    const describe = (r) => (r.steps || []).map((s) => `${s.ok ? '✓' : '✗'} ${s.step} (${s.ms} ms): ${s.message}`);
    const test = async (s, btn, res) => {
      if (!s.host.trim()) { toast('Bitte zuerst den Servernamen eintragen.', true); return; }
      btn.disabled = true; fill(res, 'wird geprüft …'); res.className = 'hint';
      try {
        const r = await api('POST', '/api/admin/ad/servers/test', { server: { host: s.host.trim(), port: s.port === '' ? null : Number(s.port), tls: s.tls }, shared: shared() });
        res.className = 'hint ' + (r.ok ? 'ok-text' : 'bad-text');
        fill(res, h('strong', null, r.ok ? `${r.server}: in Ordnung` : `${r.server}: Problem gefunden`), r.dnsHostName ? ` (${r.dnsHostName})` : '', h('ul', { class: 'plainlist' }, describe(r).map((t) => h('li', null, t))));
      } catch (e) { res.className = 'hint bad-text'; fill(res, e.message); } finally { btn.disabled = false; }
    };
    const draw = () => {
      fill(wrap,
        f.fromHost ? h('div', { class: 'notice' }, 'Bisher war ein einzelner Domänencontroller eingetragen (Auth.Ad.Host). Er steht hier als erster Eintrag; weitere Server derselben Domäne fügen Sie unten hinzu.') : null,
        list.length ? h('div', { class: 'table-wrap flat' }, h('table', { class: 'data src-table' },
          h('thead', null, h('tr', null, h('th', null, 'Priorität'), h('th', null, 'Server (FQDN oder IP)'), h('th', null, 'Port'), h('th', null, 'Verschlüsselung'), h('th', null, ''))),
          h('tbody', null, list.map((s, i) => {
            const hn = h('input', { type: 'text', class: 'mono', value: s.host, maxlength: '255', spellcheck: 'false', autocomplete: 'off', placeholder: 'z. B. dc01.schule.local', 'aria-label': `Server ${i + 1}` });
            const pt = h('input', { type: 'number', min: '1', max: '65535', step: '1', value: s.port === null ? '' : String(s.port), class: 'num-in', placeholder: String((shared().port) || ''), 'aria-label': `Port Server ${i + 1}` });
            const tl = select(AD_TLS, s.tls, (v) => { s.tls = v; changed(); });
            hn.addEventListener('input', () => { s.host = hn.value; changed(); });
            pt.addEventListener('input', () => { s.port = pt.value; changed(); });
            const res = h('div', { class: 'hint' });
            const testBtn = h('button', { class: 'btn small', type: 'button', onclick: () => test(s, testBtn, res) }, 'Verbindung testen');
            return [h('tr', null,
              h('td', { class: 'src-order' }, h('span', { class: 'muted' }, `${i + 1}${i === 0 ? ' (bevorzugt)' : ''} `),
                h('button', { class: 'btn small ghost', type: 'button', disabled: i === 0, 'aria-label': 'nach oben', onclick: () => move(i, -1) }, '↑'),
                h('button', { class: 'btn small ghost', type: 'button', disabled: i === list.length - 1, 'aria-label': 'nach unten', onclick: () => move(i, 1) }, '↓')),
              h('td', null, hn), h('td', null, pt), h('td', null, tl),
              h('td', { class: 'actions' }, testBtn, ' ', h('button', { class: 'btn small danger', type: 'button', onclick: () => { list.splice(i, 1); changed(); draw(); } }, 'Entfernen'))),
            h('tr', { class: 'ad-test-row' }, h('td', { colspan: '5' }, res))];
          }).flat())))
          : h('p', { class: 'muted' }, 'Kein Domänencontroller eingetragen – Anmeldung nur mit lokalen Konten.'),
        h('div', { class: 'src-add' }, h('button', { class: 'btn small', type: 'button', disabled: list.length >= 10, onclick: () => { list.push({ host: '', port: '', tls: '' }); draw(); } }, '+ Domänencontroller hinzufügen')),
        h('div', { class: 'hint' }, 'Alle Server müssen zur selben Domäne gehören (gleicher Basis-DN, gleiches Dienstkonto). Der Test prüft Erreichbarkeit, Verschlüsselung, Anmeldung des Dienstkontos und die Domäne – mit den Angaben auf dieser Seite, auch ungespeichert.'),
        status);
    };
    const loadStatus = async () => {
      let d;
      try { d = await api('GET', '/api/admin/ad/servers'); } catch (e) { fill(status, h('p', { class: 'hint bad-text' }, e.message)); return; }
      if (!d.enabled) { fill(status); return; }
      const resetBtn = h('button', { class: 'btn small', type: 'button', onclick: async () => {
        resetBtn.disabled = true;
        try { const r = await api('POST', '/api/admin/ad/servers/reset', {}); toast(r.released ? `${plural(r.released, 'gemerkter Ausfall', 'gemerkte Ausfälle')} zurückgesetzt.` : 'Kein Server war als ausgefallen gemerkt.'); loadStatus(); } catch (e) { toast(e.message, true); resetBtn.disabled = false; }
      } }, 'Gemerkte Ausfälle zurücksetzen');
      fill(status, h('h3', null, 'Zustand (gespeicherte Einstellungen)'),
        h('div', { class: 'table-wrap flat' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Nr.'), h('th', null, 'Server'), h('th', null, 'Zustand'), h('th', null, 'Zuletzt erreicht'), h('th', null, 'Letzter Fehler'))),
          h('tbody', null, d.servers.map((s) => {
            const stt = AD_STATE[s.state] || AD_STATE.unknown;
            return h('tr', null, h('td', null, String(s.position)),
              h('td', { class: 'mono' }, `${s.host}:${s.port}`, ' ', s.preferred ? badge('bevorzugt') : null, ' ', s.current ? badge('in Benutzung', 'ok') : null),
              h('td', null, badge(stt[0], stt[1]), s.skippedUntil ? h('div', { class: 'hint' }, 'übersprungen bis ' + fmtDateTime(s.skippedUntil)) : null),
              h('td', null, s.lastOk ? `${fmtDateTime(s.lastOk)} (${s.lastMs} ms)` : '–'),
              h('td', null, s.lastError ? h('span', { title: s.lastError }, `${fmtDateTime(s.lastErrorAt)}: ${s.lastError.length > 120 ? s.lastError.slice(0, 120) + ' …' : s.lastError}`) : '–'));
          })))),
        h('div', { class: 'src-add' }, h('span', { class: 'muted' }, `Verbindungsaufbau höchstens ${d.connectTimeoutSeconds} s je Server; ausgefallene Server werden ${d.holdSeconds} s übersprungen.`), ' ',
          h('button', { class: 'btn small', type: 'button', onclick: () => loadStatus() }, 'Aktualisieren'), ' ', resetBtn, ' ',
          h('button', { class: 'btn small', type: 'button', onclick: async (e) => {
            e.target.disabled = true;
            try { applyAdHealth(await api('POST', '/api/admin/ad/health/check', {}), true); } catch (x) { toast(x.message, true); }
            loadStatus();
          } }, 'Alle jetzt prüfen')),
        d.health ? h('p', { class: 'hint' }, d.health.intervalSeconds ? `Hintergrundprüfung aller Server alle ${d.health.intervalSeconds} s` : 'Hintergrundprüfung ausgeschaltet (Auth.Ad.HealthCheckSeconds = 0)',
          d.health.checkedAt ? `, zuletzt ${fmtDateTime(d.health.checkedAt)}` : '', '.',
          d.health.configError ? h('span', { class: 'bad-text' }, ' Einrichtung fehlerhaft: ' + d.health.configError) : null) : null,
        d.events.length ? h('details', null, h('summary', null, 'Letzte Ereignisse'), h('ul', { class: 'plainlist' }, d.events.map((e) => h('li', null, `${fmtDateTime(e.ts)} – ${AD_EVENT[e.action] || e.action} ${e.target || ''}`, e.details && e.details.message ? h('span', { class: 'muted' }, ` (${e.details.message})`) : null)))) : null);
    };
    draw();
    loadStatus();
    return wrap;
  }

  // Abstand der Abrufe je Dienst: Tabelle Dienstname -> Millisekunden
  function hostDelaysEditor(f, mark) {
    let rows = Object.entries(f.value || {}).map(([k, v]) => [k, v]).sort((a, b) => a[0].localeCompare(b[0]));
    const wrap = h('div', { class: 'hd-editor' });
    const changed = () => mark(Object.fromEntries(rows.filter(([k]) => k.trim()).map(([k, v]) => [k.trim().toLowerCase(), v === '' || v === null ? 0 : Number(v)])));
    const draw = () => {
      fill(wrap,
        h('div', { class: 'table-wrap flat' }, h('table', { class: 'data hd-table' },
          h('thead', null, h('tr', null, h('th', null, 'Dienst (Hostname)'), h('th', null, 'Mindestabstand (ms)'), h('th', null, ''))),
          h('tbody', null, rows.map((r, i) => {
            const hn = h('input', { type: 'text', class: 'mono', value: r[0], maxlength: '253', spellcheck: 'false', autocomplete: 'off', placeholder: 'z. B. example.org', 'aria-label': 'Dienst' });
            const ms = h('input', { type: 'number', min: '0', max: '60000', step: '50', value: String(r[1]), class: 'num-in', 'aria-label': 'Millisekunden' });
            hn.addEventListener('input', () => { r[0] = hn.value; changed(); });
            ms.addEventListener('input', () => { r[1] = ms.value; changed(); });
            return h('tr', null, h('td', null, hn), h('td', null, ms), h('td', { class: 'actions' }, h('button', { class: 'btn small ghost', type: 'button', onclick: () => { rows.splice(i, 1); changed(); draw(); } }, 'Entfernen')));
          })))),
        h('div', { class: 'src-add' }, h('button', { class: 'btn small', type: 'button', onclick: () => { rows.push(['', 1000]); draw(); } }, '+ Dienst hinzufügen')),
        h('div', { class: 'hint' }, 'Gilt für den Dienst und seine Unterdomänen (z. B. „dnb.de“ auch für services.dnb.de). Dienste aus der Grundeinstellung bleiben nach dem Entfernen mit 0 (keine Pause) bestehen.'));
    };
    draw();
    return wrap;
  }

  // Funktionsdeklarationen (hochgezogen): die Navigation oben verweist schon vorher darauf
  function viewSettings(box) { return settingsPage(box, 'settings'); }
  function viewSources(box) { return settingsPage(box, 'sources'); }
  async function settingsPage(box, page) {
    const isSources = page === 'sources';
    const pageTitle = { settings: 'Einstellungen', sources: 'Datenquellen', update: 'Updates' }[page];
    const d = await api('GET', '/api/admin/settings' + (page === 'settings' ? '' : '?page=' + page));
    const edits = new Map();     // Pfad -> neuer Wert
    const resets = new Set();    // Pfade: zurück auf Datei/Standard
    const clears = new Set();    // Schlüssel leeren
    const saveBtn = h('button', { class: 'btn primary', type: 'button', disabled: true }, 'Änderungen speichern');
    const discardBtn = h('button', { class: 'btn', type: 'button', disabled: true, onclick: () => renderRoute() }, 'Verwerfen');
    const countEl = h('span', { class: 'muted' });
    const refresh = () => {
      const n = edits.size + resets.size + clears.size;
      saveBtn.disabled = !n; discardBtn.disabled = !n;
      fill(saveBtn, n ? `Änderungen speichern (${n})` : 'Änderungen speichern');
      fill(countEl, n ? `${plural(n, 'Änderung', 'Änderungen')} noch nicht gespeichert` : 'Keine offenen Änderungen');
    };
    const same = (a, b) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
    function control(f, rowEl) {
      const mark = (v) => { if (same(v, f.value)) edits.delete(f.path); else edits.set(f.path, v); rowEl.classList.toggle('changed', edits.has(f.path)); resets.delete(f.path); refresh(); };
      const dis = !!f.readonly;
      switch (f.type) {
        case 'sources': return sourcesEditor(f, mark, d);
        case 'hostdelays': return hostDelaysEditor(f, mark);
        case 'adservers': return adServersEditor(f, mark, () => {
          const sv = (p, k) => (edits.has(p) ? edits.get(p) : (f.shared || {})[k]);
          return { port: sv('Auth.Ad.Port', 'port'), ssl: !!sv('Auth.Ad.UseSsl', 'ssl'), startTls: !!sv('Auth.Ad.UseStartTls', 'startTls') };
        });
        case 'bool': { const cb = h('input', { type: 'checkbox', checked: !!f.value, disabled: dis }); cb.addEventListener('change', () => mark(cb.checked)); return h('label', { class: 'check' }, cb, 'ja'); }
        case 'int': { const el = h('input', { type: 'number', min: String(f.min), max: String(f.max), step: '1', value: f.value ?? '', disabled: dis, class: 'num-in' }); el.addEventListener('input', () => mark(el.value === '' ? null : Number(el.value))); return el; }
        case 'enum': { const el = select(f.options.map((o) => [o.value, o.label]), f.value ?? '', (v) => mark(v), { disabled: dis }); return el; }
        case 'time': { const el = h('input', { type: 'time', step: '60', value: f.value || '', disabled: dis }); el.addEventListener('input', () => mark(el.value)); return el; }
        case 'list': { const el = h('textarea', { rows: String(Math.min(6, Math.max(2, (f.value || []).length + 1))), disabled: dis, spellcheck: 'false' }); el.value = (f.value || []).join('\n'); el.addEventListener('input', () => mark(el.value.split('\n').map((x) => x.trim()).filter(Boolean))); return el; }
        case 'multi': {
          let cur = [...(f.value || [])];
          const order = h('div', { class: 'hint' });
          const drawOrder = () => fill(order, cur.length ? 'Reihenfolge: ' + cur.map((v) => (f.options.find((o) => o.value === v) || { label: v }).label).join(' → ') : 'keine Quelle');
          drawOrder();
          return h('div', { class: 'set-multi' }, f.options.map((o) => {
            const cb = h('input', { type: 'checkbox', checked: cur.includes(o.value), disabled: dis });
            cb.addEventListener('change', () => { cur = cb.checked ? [...cur.filter((x) => x !== o.value), o.value] : cur.filter((x) => x !== o.value); drawOrder(); mark([...cur]); });
            return h('label', { class: 'check' }, cb, o.label);
          }), order);
        }
        case 'secret': {
          const el = h('input', { type: 'password', autocomplete: 'new-password', placeholder: f.isSet ? 'gesetzt – leer lassen = unverändert' : 'nicht gesetzt', disabled: dis });
          el.addEventListener('input', () => { if (el.value) edits.set(f.path, el.value); else edits.delete(f.path); rowEl.classList.toggle('changed', !!el.value); refresh(); });
          if (!f.isSet) return el;
          const cl = h('input', { type: 'checkbox', disabled: dis });
          cl.addEventListener('change', () => { if (cl.checked) clears.add(f.path); else clears.delete(f.path); rowEl.classList.toggle('changed', cl.checked); refresh(); });
          return h('div', null, el, h('label', { class: 'check' }, cl, 'Schlüssel löschen'));
        }
        default: { const el = h('input', { type: 'text', value: f.value ?? '', disabled: dis, spellcheck: 'false', autocomplete: 'off' }); el.addEventListener('input', () => mark(el.value)); return el; }
      }
    }
    const nav = h('nav', { class: 'set-nav', 'aria-label': 'Bereiche' });
    const cards = d.sections.map((sec) => {
      nav.append(h('a', { href: '#', class: 'chipbtn', onclick: (e) => { e.preventDefault(); document.getElementById('set-' + sec.id).scrollIntoView({ behavior: 'smooth', block: 'start' }); } }, sec.title));
      const rows = sec.fields.map((f) => {
        const wide = f.type === 'sources' || f.type === 'hostdelays' || f.type === 'adservers';
        const row = h('div', { class: 'set-row' + (wide ? ' wide' : ''), 'data-path': f.path });
        const src = SETTING_SOURCE[f.source] || SETTING_SOURCE.standard;
        const resetBtn = f.source === 'ui' && !f.readonly ? h('button', { class: 'btn small ghost', type: 'button', title: 'Standardwert verwenden (löscht den Wert aus der Datenbank)', onclick: () => {
          if (resets.has(f.path)) { resets.delete(f.path); resetBtn.setAttribute('aria-pressed', 'false'); } else { resets.add(f.path); edits.delete(f.path); resetBtn.setAttribute('aria-pressed', 'true'); }
          row.classList.toggle('changed', resets.has(f.path)); refresh();
        } }, 'Zurücksetzen') : null;
        row.append(h('div', { class: 'set-label' }, wide ? h('strong', null, f.label) : h('label', null, f.label),
          h('div', { class: 'set-meta' }, h('code', null, f.path), f.readonly ? badge('nur in der Umgebungsdatei') : (f.source !== 'standard' ? badge(src[0], src[1]) : null), f.restart && !f.readonly ? badge(f.pending ? 'wartet auf Neustart' : 'Neustart nötig', f.pending ? 'bad' : '') : null, resetBtn),
          f.help ? h('div', { class: 'hint' }, f.help) : null),
          h('div', { class: 'set-ctl' }, control(f, row)));
        return row;
      });
      return h('section', { class: 'card set-sec', id: 'set-' + sec.id }, h('h2', null, sec.title), sec.note ? h('p', { class: 'muted' }, sec.note) : null, rows);
    });
    saveBtn.addEventListener('click', async () => {
      const body = { values: Object.fromEntries(edits), reset: [...resets], clear: [...clears] };
      const restartFields = [...edits.keys(), ...resets].filter((p) => d.sections.some((s) => s.fields.some((f) => f.path === p && f.restart)));
      if ((edits.has('Update.Repository') || resets.has('Update.Repository')) && !(await confirmBox('Quelle der Updates ändern?', `Neue Versionen kommen künftig aus dem GitHub-Repository ${edits.get('Update.Repository') || 'der Voreinstellung'}. Der Server installiert Programme aus dieser Quelle mit root-Rechten – tragen Sie nur ein Repository ein, dem Sie vertrauen. Der Zugriffsschlüssel muss Leserecht auf das Repository haben. Die Änderung steht im Protokoll.`, 'Quelle ändern'))) return;
      if (restartFields.length && !(await confirmBox('Einstellungen mit Neustart speichern?', `Diese Werte gelten erst nach einem Neustart des Dienstes: ${restartFields.join(', ')}. Falsche Angaben (z. B. Adresse oder Anmeldung) können den Start verhindern – bei ungültigen Werten startet der Server mit den Standardwerten und meldet das im Protokoll.`, 'Speichern'))) return;
      saveBtn.disabled = true;
      try {
        const r = await api('PUT', '/api/admin/settings', body);
        toast(`${plural(r.changed, 'Einstellung', 'Einstellungen')} gespeichert` + (r.restart.length ? ` – ${plural(r.restart.length, 'Wert gilt', 'Werte gelten')} nach dem Neustart.` : ' und sofort wirksam.'));
        try { Object.assign(BRAND, await api('GET', '/api/branding')); applyBrand(pageTitle); } catch { /* Titel bleibt */ }
        renderRoute();
      } catch (e) { toast(e.message, true); refresh(); }
    });
    // Seite „Updates“: nur die Felder und die Speicherleiste, Überschrift und Zustand baut viewUpdates
    if (page === 'update') {
      box.append(...cards, h('div', { class: 'set-bar' }, countEl, h('div', { class: 'spacer' }), discardBtn, saveBtn));
      refresh();
      return;
    }
    const intro = isSources
      ? h('div', { class: 'card' },
        h('p', null, 'Hier legen Sie fest, woher S.A.M. Katalogdaten und Titelbilder holt: Bibliotheksverbünde und Kataloge per SRU oder Z39.50, die freien Dienste Open Library und Google Books sowie die Quellen für Titelbilder und die Bildersuche. Die Angaben speichert der Server in der Datenbank.'),
        h('ul', { class: 'plainlist' },
          h('li', null, 'Alle Änderungen gelten sofort. „Zurücksetzen“ löscht einen Wert aus der Datenbank; dann gilt wieder der Standardwert.'),
          h('li', null, 'Quellen werden bei einer Suche in der Reihenfolge der Liste befragt – je Grundart nur die passenden. Mit „Testen“ prüfen Sie eine Quelle sofort.'),
          h('li', null, 'Zugangsschlüssel (Google Books, Google-Bildersuche) tragen Sie hier ein oder – besser – als Umgebungsvariable auf dem Server hinterlegen. Direkt eingetragene Schlüssel werden nie angezeigt und nicht in die Sicherung übernommen.')),
        d.overridesError ? h('div', { class: 'notice warn' }, 'Gespeicherte Einstellungen sind unlesbar und werden nicht verwendet: ', d.overridesError, '. Bitte die Zeilen in der Tabelle app_settings löschen (siehe README).') : null)
      : h('div', { class: 'card' },
        h('p', null, 'Alle Einstellungen speichert der Server in der Datenbank. „Zurücksetzen“ löscht einen Wert aus der Datenbank; dann gilt wieder der Standardwert.'),
        h('ul', { class: 'plainlist' },
          h('li', null, 'Die meisten Werte gelten sofort. Werte mit „Neustart nötig“ (Adresse, Worker) gelten nach dem nächsten Neustart des Dienstes.'),
          h('li', null, 'Die Angaben zur Datenbank selbst und Kennwörter bleiben in der Umgebungsdatei auf dem Server (er braucht sie, bevor er die Datenbank erreicht); hier stehen nur die Namen der Umgebungsvariablen.'),
          h('li', null, 'Quellen für Katalogdaten und Titelbilder (inkl. Z39.50) stellen Sie unter „Datenquellen“ ein.')),
        d.pending.length ? h('div', { class: 'notice warn' }, h('strong', null, 'Wartet auf Neustart: '), d.pending.join(', '), '. Bitte den Dienst neu starten (Linux: sudo systemctl restart sam; Windows: Bibliothek-Beenden und Bibliothek-Starten).') : null,
        d.overridesError ? h('div', { class: 'notice warn' }, 'Gespeicherte Einstellungen sind unlesbar und werden nicht verwendet: ', d.overridesError, '. Bitte die Zeilen in der Tabelle app_settings löschen (siehe README).') : null);
    box.append(h('h1', null, isSources ? 'Datenquellen' : 'Einstellungen'), intro, nav, ...cards,
      h('div', { class: 'set-bar' }, countEl, h('div', { class: 'spacer' }), discardBtn, saveBtn));
    refresh();
    // Sprung zu einem Abschnitt (z. B. #/einstellungen?abschnitt=ad aus der AD-Warnleiste, ab 19.1); die Ansicht wird erst nach dem Aufbau eingehängt
    const want = currentRoute().params.get('abschnitt');
    if (want) {
      let tries = 0;
      const go = () => { const el = document.getElementById('set-' + want); if (el && el.isConnected) el.scrollIntoView({ block: 'start' }); else if (tries++ < 20) setTimeout(go, 50); };
      setTimeout(go, 0);
    }
  }

  // ------------------------------------------------------------------ Updates aus dem GitHub-Repository (Schulträger)
  // Beschreibung eines Releases (einfaches Markdown) als Elemente – bewusst nur Überschriften, Listen und Absätze, kein HTML
  function releaseNotes(text) {
    const out = h('div', { class: 'update-notes' });
    let list = null, last = null;
    for (const raw of String(text || '').split(/\r?\n/)) {
      const line = raw.replace(/\*\*|`/g, '');
      const head = /^#{1,6}\s+(.*)$/.exec(line);
      const item = /^\s*[-*]\s+(.*)$/.exec(line);
      if (!line.trim()) { list = null; last = null; } else if (head) { list = null; last = null; out.append(h('h4', null, head[1])); } else if (item) {
        if (!list) { list = h('ul'); out.append(list); }
        last = h('li', null, item[1]);
        list.append(last);
      } else if (last) last.append(' ' + line.trim());
      else { list = null; last = h('p', null, line.trim()); out.append(last); }
    }
    return out;
  }
  const UPDATE_RUN = { running: ['läuft', 'warn'], ok: ['installiert', 'ok'], failed: ['fehlgeschlagen', 'bad'], rolledback: ['zurückgesetzt', 'warn'] };
  const FILE_STATUS = { added: 'neu', modified: 'geändert', removed: 'entfernt', renamed: 'umbenannt', changed: 'geändert', copied: 'kopiert' };

  async function viewUpdates(box) {
    const status = h('div');
    const settings = h('div', { class: 'update-settings' });
    box.append(h('h1', null, 'Updates'), status, settings);
    let d = await api('GET', '/api/admin/update');
    let polling = false;
    const busy = () => !!d.request || (d.run && d.run.state === 'running');
    const table = (heads, rows) => h('div', { class: 'table-wrap flat' }, h('table', { class: 'data compact' },
      h('thead', null, h('tr', null, heads.map((t) => h('th', null, t)))), h('tbody', null, rows.map((r) => h('tr', null, r.map((c) => h('td', null, c)))))));

    async function act(btn, label, path, body, done) {
      btn.disabled = true; fill(btn, label);
      try { d = await api('POST', path, body); if (done) toast(done); } catch (e) { toast(e.message, true); }
      draw();
    }

    function stateCard() {
      const c = d.check;
      const latest = c && c.ok ? c.latest : null;
      const checkBtn = h('button', { class: 'btn' + (latest ? '' : ' primary'), type: 'button' }, 'Auf Updates prüfen');
      checkBtn.addEventListener('click', () => act(checkBtn, 'Prüfe …', '/api/admin/update/check', {}));
      let installBtn = null;
      if (latest && latest.hasPackage && d.installReady && !busy()) {
        installBtn = h('button', { class: 'btn primary', type: 'button' }, `Version ${latest.version} installieren`);
        installBtn.addEventListener('click', async () => {
          if (!(await confirmBox(`Version ${latest.version} installieren?`, `S.A.M. wird von ${d.currentVersion} auf ${latest.version} aktualisiert (Paket ${latest.package} aus ${d.repository}). Vorher wird die Datenbank gesichert. Der Dienst startet dabei neu: Alle Angemeldeten müssen sich danach erneut anmelden, offene Eingaben gehen verloren.`, 'Jetzt installieren'))) return;
          act(installBtn, 'Wird angefordert …', '/api/admin/update/install', { version: latest.version }, 'Update angefordert.');
        });
      }
      const stat = (num, lbl) => h('div', { class: 'stat' }, h('div', { class: 'num sm' }, num), h('div', { class: 'lbl' }, lbl));
      let newest = 'noch nicht geprüft';
      if (c) newest = !c.ok ? 'unbekannt' : latest ? latest.version : d.currentVersion;
      return h('div', { class: 'card' }, h('h2', { class: 'first' }, 'Stand'),
        h('div', { class: 'stats' },
          stat(d.currentVersion, 'installierte Version' + (d.commit ? ` (${d.commit.slice(0, 7)})` : '')),
          stat(newest, 'neueste Version'),
          stat(c ? fmtDateTime(c.checkedAt) : '–', 'zuletzt geprüft')),
        h('p', { class: 'muted' }, 'Quelle: GitHub-Repository ', h('code', null, d.repository || '–'),
          d.repositorySource === 'env' ? ' (in der Umgebungsdatei festgelegt)' : d.repositorySource === 'ui' ? ' (unten eingestellt)' : '',
          d.tokenSource === 'env' ? ' · Zugriffsschlüssel aus der Umgebungsdatei' : '',
          d.autoInstall && d.installReady ? ` · automatische Installation ab ${d.installTime} Uhr` : ''),
        d.repositoryError ? h('div', { class: 'notice warn' }, d.repositoryError) : null,
        !d.tokenSet ? h('div', { class: 'notice warn' }, 'Es ist noch kein GitHub-Zugriffsschlüssel hinterlegt. Für ein privates Repository tragen Sie ihn unten unter „Einstellungen“ ein.') : null,
        !d.installReady ? h('div', { class: 'notice warn' }, d.platform === 'windows'
          ? 'Unter Windows lassen sich Versionen prüfen und vergleichen. Zum Installieren das Windows-Paket aus dem Release bei GitHub laden, entpacken und Install-Windows.cmd ausführen.'
          : 'Die Installation aus der Oberfläche ist auf diesem Server nicht eingerichtet. Führen Sie dort einmal sudo sam-setup aus (bei einer Installation aus dem ZIP-Paket: sudo ./install.sh).') : null,
        c && !c.ok ? h('div', { class: 'notice warn' }, h('strong', null, 'Prüfung fehlgeschlagen: '), c.error) : null,
        c && c.ok && !latest ? h('p', null, badge(c.note ? 'keine Veröffentlichung' : 'aktuell', c.note ? 'warn' : 'ok'), ' ', c.note || 'Es gibt keine neuere Version.') : null,
        latest && !latest.hasPackage ? h('div', { class: 'notice warn' }, `Version ${latest.version} ist veröffentlicht, enthält aber (noch) kein Paket ${latest.package}.`) : null,
        h('div', { class: 'toolbar toolbar-top' }, checkBtn, installBtn));
    }

    function newsCard() {
      const c = d.check;
      if (!c || !c.ok || !c.available) return null;
      const cmp = c.compare;
      return h('div', { class: 'card' }, h('h2', { class: 'first' }, 'Was ist neu?'),
        c.releases.map((r) => h('section', { class: 'update-release' },
          h('h3', null, `Version ${r.version}`, r.prerelease ? h('span', null, ' ', badge('Vorabversion', 'warn')) : null,
            h('small', null, ' ' + [r.name && !r.name.includes(r.version) ? r.name : '', r.publishedAt ? fmtDate(r.publishedAt.slice(0, 10)) : ''].filter(Boolean).join(' · '))),
          releaseNotes(r.notes))),
        c.compareNote ? h('p', { class: 'muted' }, c.compareNote) : null,
        cmp ? h('details', { class: 'update-diff' },
          h('summary', null, `Änderungen im Programm: ${plural(cmp.totalCommits, 'Commit', 'Commits')}, ${plural(cmp.files.length, 'Datei', 'Dateien')}`),
          cmp.truncated ? h('p', { class: 'muted' }, 'Die Liste ist gekürzt.') : null,
          table(['Commit', 'Änderung', 'von', 'am'], cmp.commits.map((x) => [h('code', null, x.sha), x.subject, x.author, fmtDateTime(x.date)])),
          table(['Datei', 'Art', 'Zeilen'], cmp.files.map((f) => [f.name, FILE_STATUS[f.status] || f.status, `+${f.additions} −${f.deletions}`]))) : null);
    }

    function runCard() {
      const r = d.run;
      if (!r && !d.request) return null;
      const st = r ? (UPDATE_RUN[r.state] || [r.state, '']) : null;
      return h('div', { class: 'card' }, h('h2', { class: 'first' }, 'Letzte Installation'),
        d.request ? h('div', { class: 'notice' }, `Version ${d.request.tag} ist angefordert (${fmtDateTime(d.request.requestedAt)}) und wird gleich vom Update-Dienst übernommen. Bleibt diese Meldung stehen, prüfen Sie auf dem Server: systemctl status sam-update.path`) : null,
        r ? h('p', null, badge(st[0], st[1]), ` ${r.fromVersion} → ${r.toVersion} · ${fmtDateTime(r.startedAt)}`, r.requestedBy ? ` · ${r.requestedBy === 'system' ? 'automatisch' : 'von ' + r.requestedBy}` : '') : null,
        r ? h('p', null, r.state === 'running' ? `${r.phase} …` : r.message) : null,
        r && r.state === 'ok' ? h('button', { class: 'btn', type: 'button', onclick: () => location.reload() }, 'Oberfläche neu laden') : null,
        d.log ? h('details', null, h('summary', null, 'Protokoll'), h('pre', { class: 'update-log' }, d.log)) : null);
    }

    // Während eines Laufs nachfragen; beim Neustart des Dienstes ist er kurz nicht erreichbar
    function poll() {
      if (polling || !busy()) return;
      polling = true;
      setTimeout(async () => {
        polling = false;
        if (!box.isConnected) return;
        try { d = await api('GET', '/api/admin/update'); draw(); } catch (e) {
          if (e.status !== 401) poll(); // 401: neu angemeldet wird über den Anmeldedialog
        }
      }, 3000);
    }
    function draw() {
      fill(status, stateCard(), runCard(), newsCard());
      poll();
    }
    draw();
    await settingsPage(settings, 'update');
  }

  // ------------------------------------------------------------------ Excel-Dateien (.xlsx) im Browser lesen – ohne Bibliothek (Zip + XML)
  async function inflateRaw(bytes) {
    if (typeof DecompressionStream === 'undefined') throw new Error('Dieser Browser kann Excel-Dateien nicht entpacken. Bitte einen aktuellen Browser verwenden (Edge, Chrome, Firefox oder Safari).');
    const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
    return new Uint8Array(await new Response(stream).arrayBuffer());
  }
  function readZip(buf) {
    const dv = new DataView(buf);
    const u8 = new Uint8Array(buf);
    let eocd = -1;
    for (let i = buf.byteLength - 22; i >= Math.max(0, buf.byteLength - 65557); i--) { if (dv.getUint32(i, true) === 0x06054b50) { eocd = i; break; } }
    if (eocd < 0) throw new Error('Die Datei ist keine Excel-Datei (.xlsx). Ältere .xls-Dateien bitte in Excel als „Excel-Arbeitsmappe (.xlsx)“ speichern.');
    const count = dv.getUint16(eocd + 10, true);
    let p = dv.getUint32(eocd + 16, true);
    const dec = new TextDecoder();
    const files = new Map();
    for (let n = 0; n < count; n++) {
      if (p + 46 > buf.byteLength || dv.getUint32(p, true) !== 0x02014b50) throw new Error('Die Excel-Datei ist beschädigt.');
      const nlen = dv.getUint16(p + 28, true), xlen = dv.getUint16(p + 30, true), clen = dv.getUint16(p + 32, true);
      files.set(dec.decode(u8.subarray(p + 46, p + 46 + nlen)), { method: dv.getUint16(p + 10, true), csize: dv.getUint32(p + 20, true), off: dv.getUint32(p + 42, true) });
      p += 46 + nlen + xlen + clen;
    }
    return {
      async text(name) {
        const f = files.get(name);
        if (!f) return null;
        const start = f.off + 30 + dv.getUint16(f.off + 26, true) + dv.getUint16(f.off + 28, true);
        const raw = u8.subarray(start, start + f.csize);
        if (f.method !== 0 && f.method !== 8) throw new Error('Die Excel-Datei verwendet ein nicht unterstütztes Packverfahren.');
        return dec.decode(f.method === 0 ? raw : await inflateRaw(raw));
      },
    };
  }
  const XLSX_DATE_FORMATS = new Set([14, 15, 16, 17, 18, 19, 20, 21, 22, 27, 30, 36, 45, 46, 47, 50, 57]);
  function xmlDoc(text) {
    const d = new DOMParser().parseFromString(text, 'application/xml');
    if (d.getElementsByTagName('parsererror').length) throw new Error('Die Excel-Datei ist beschädigt (XML).');
    return d;
  }
  const byTag = (node, tag) => Array.from(node.getElementsByTagName(tag));
  const kids = (node, name) => Array.from(node.children).filter((x) => x.localName === name);
  const colLetter = (i) => { let s = ''; let n = Number(i) + 1; while (n > 0) { const m = (n - 1) % 26; s = String.fromCharCode(65 + m) + s; n = Math.floor((n - 1) / 26); } return s; };
  function colIndex(ref) { const m = /^([A-Z]+)/.exec(ref || ''); if (!m) return -1; let n = 0; for (const ch of m[1]) n = n * 26 + (ch.charCodeAt(0) - 64); return n - 1; }
  function excelDate(serial) { const d = new Date(Math.round((serial - 25569) * 86400000)); return `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, '0')}-${String(d.getUTCDate()).padStart(2, '0')}`; }
  // Ergebnis: [{ name, rows: [{ n: Zeilennummer in Excel, cells: [Text je Spalte] }] }]
  async function readXlsx(file) {
    const zip = readZip(await file.arrayBuffer());
    const wbText = await zip.text('xl/workbook.xml');
    if (!wbText) throw new Error('Die Datei ist keine Excel-Arbeitsmappe (.xlsx).');
    const wb = xmlDoc(wbText);
    const rels = {};
    const relText = await zip.text('xl/_rels/workbook.xml.rels');
    if (relText) for (const r of byTag(xmlDoc(relText), 'Relationship')) rels[r.getAttribute('Id')] = r.getAttribute('Target') || '';
    const shared = [];
    const ssText = await zip.text('xl/sharedStrings.xml');
    if (ssText) for (const si of byTag(xmlDoc(ssText), 'si')) shared.push(byTag(si, 't').filter((t) => !t.closest('rPh')).map((t) => t.textContent).join(''));
    const dateStyles = new Set();
    const stText = await zip.text('xl/styles.xml');
    if (stText) {
      const sd = xmlDoc(stText);
      const custom = {};
      for (const nf of byTag(sd, 'numFmt')) custom[nf.getAttribute('numFmtId')] = nf.getAttribute('formatCode') || '';
      const xfs = byTag(sd, 'cellXfs')[0];
      if (xfs) kids(xfs, 'xf').forEach((xf, i) => {
        const id = Number(xf.getAttribute('numFmtId') || 0);
        const code = custom[id] === undefined ? null : custom[id].replace(/"[^"]*"|\[[^\]]*\]|\\./g, '');
        if (XLSX_DATE_FORMATS.has(id) || (code !== null && /[dmy]/i.test(code))) dateStyles.add(i);
      });
    }
    const sheets = [];
    for (const s of byTag(wb, 'sheet')) {
      const target = rels[s.getAttribute('r:id')] || '';
      if (!target) continue;
      const path = target.startsWith('/') ? target.slice(1) : 'xl/' + target.replace(/^\.\//, '');
      const text = await zip.text(path);
      if (!text) continue;
      const rows = [];
      for (const r of byTag(xmlDoc(text), 'row')) {
        const n = Number(r.getAttribute('r')) || (rows.length ? rows[rows.length - 1].n + 1 : 1);
        const cells = [];
        let next = 0;
        for (const c of kids(r, 'c')) {
          let ci = colIndex(c.getAttribute('r'));
          if (ci < 0) ci = next;
          next = ci + 1;
          const t = c.getAttribute('t') || 'n';
          const vEl = kids(c, 'v')[0];
          const v = vEl ? vEl.textContent : '';
          let val = '';
          if (t === 's') val = shared[Number(v)] ?? '';
          else if (t === 'inlineStr') { const is = kids(c, 'is')[0]; val = is ? byTag(is, 't').map((x) => x.textContent).join('') : ''; }
          else if (t === 'b') val = v === '1' ? 'ja' : 'nein';
          else if (t === 'str' || t === 'd') val = v;
          else if (t !== 'e' && v !== '') {
            const num = Number(v);
            if (!Number.isFinite(num)) val = v;
            else if (dateStyles.has(Number(c.getAttribute('s') || 0)) && num > 0 && num < 2958466) val = excelDate(num);
            else val = Number.isInteger(num) ? String(num) : String(Number(num.toPrecision(15)));
          }
          cells[ci] = String(val).trim();
        }
        rows.push({ n, cells: Array.from(cells, (x) => x || '') });
      }
      sheets.push({ name: s.getAttribute('name') || `Blatt ${sheets.length + 1}`, rows });
    }
    if (!sheets.length) throw new Error('Die Arbeitsmappe enthält keine lesbaren Tabellenblätter.');
    return sheets;
  }

  // ------------------------------------------------------------------ Schulträger: Geräte-Import (Excel)
  // Die Datei wird im Browser gelesen; an den Server gehen nur die zugeordneten Spalten (Probelauf, dann Übernahme in einer Transaktion).
  const DEVICE_IMPORT_FIELDS = [
    { key: 'inv', label: 'Inventarnummer', hint: 'leer = Vergabe nach dem Nummernmuster', alias: ['inventarnummer', 'inventarnr', 'invnr', 'inventar', 'assettag', 'anlagennummer', 'inventory', 'inventorynumber'] },
    { key: 'title', label: 'Bezeichnung / Modell', hint: 'leer = Name der Grundart', alias: ['bezeichnung', 'modell', 'model', 'geraet', 'geraetetyp', 'produkt', 'typ', 'artikel', 'devicemodel', 'modellname', 'produktname'] },
    { key: 'creator', label: 'Hersteller', alias: ['hersteller', 'marke', 'manufacturer', 'brand', 'vendor'] },
    { key: 'serialNo', label: 'Seriennummer', hint: 'erkennt vorhandene Geräte, wenn keine Inventarnummer angegeben ist', alias: ['seriennummer', 'seriennr', 'serial', 'serialnumber', 'sn', 'snr'] },
    { key: 'tenant', label: 'Schule', hint: 'Kürzel, Kurzname oder Name der Schule', alias: ['schule', 'mandant', 'school', 'schulname', 'schulkuerzel', 'kuerzel'] },
    { key: 'location', label: 'Standort', alias: ['standort', 'raum', 'ort', 'location', 'room', 'lagerort'] },
    { key: 'category', label: 'Kategorie', alias: ['kategorie', 'category'] },
    { key: 'acquiredYear', label: 'Anschaffungsjahr', hint: 'Jahr oder Datum (das Jahr wird übernommen)', alias: ['anschaffungsjahr', 'anschaffung', 'anschaffungsdatum', 'kaufdatum', 'kaufjahr', 'beschaffungsjahr', 'lieferdatum', 'jahr', 'purchasedate'] },
    { key: 'condition', label: 'Zustand', alias: ['zustand', 'condition'] },
    { key: 'notes', label: 'Bemerkung', alias: ['bemerkung', 'bemerkungen', 'notiz', 'kommentar', 'anmerkung', 'notes', 'hinweis'] },
  ];
  const normHead = (s) => String(s || '').toLowerCase().replace(/ä/g, 'ae').replace(/ö/g, 'oe').replace(/ü/g, 'ue').replace(/ß/g, 'ss').replace(/[^a-z0-9]/g, '');
  const IMPORT_ACTIONS = { create: ['neu', 'ok'], update: ['aktualisieren', 'warn'], skip: ['vorhanden – unverändert', ''], error: ['Fehler', 'bad'] };

  async function viewDeviceImport(box) {
    const [kd, td] = await Promise.all([refreshKinds(), api('GET', '/api/admin/tenants')]);
    const kinds = kd.kinds.filter((k) => k.device);
    const tenants = td.tenants;
    const tName = (id) => { const t = tenants.find((x) => x.id === id); return t ? t.shortName || t.name : id || ''; };
    const st = {
      sheets: null, fileName: '', sheet: 0, header: 1, map: {}, extra: new Set(),
      kind: kinds.some((k) => k.key === 'tablet') ? 'tablet' : (kinds[0] ? kinds[0].key : ''), tenant: tenants.length === 1 ? tenants[0].id : '',
      existing: 'skip', loanable: true, bookable: false, skipErrors: false, check: null, done: null, onlyErrors: false,
    };
    box.append(h('h1', null, 'Geräte-Import (Excel)'),
      h('p', { class: 'muted' }, 'Tablets und andere Geräte, die nicht aus dem Active Directory kommen, übernehmen Sie hier aus einer Excel-Liste (z. B. Lieferliste oder Export aus der Geräteverwaltung). Die Datei wird nur in Ihrem Browser gelesen; übertragen werden die zugeordneten Spalten.'));
    if (!kinds.length) { box.append(h('div', { class: 'card' }, emptyBox('Es gibt keine Grundart für Geräte. Legen Sie zuerst unter „Grundarten“ eine an.'))); return; }
    if (!tenants.length) { box.append(h('div', { class: 'card' }, emptyBox('Es gibt noch keine Schule. Legen Sie zuerst unter „Schulen“ eine an.'))); return; }
    const s1 = h('section', { class: 'card imp-step' });
    const s2 = h('section', { class: 'card imp-step', hidden: true });
    const s3 = h('section', { class: 'card imp-step', hidden: true });
    const s4 = h('section', { class: 'card imp-step', hidden: true });
    box.append(s1, s2, s3, s4);
    const invalidate = () => { st.check = null; st.done = null; drawStep4(); };
    const sheet = () => (st.sheets ? st.sheets[st.sheet] : null);
    const headerCells = () => { const sh = sheet(); const r = sh ? sh.rows.find((x) => x.n === st.header) : null; return r ? r.cells : []; };
    const colCount = () => { const sh = sheet(); return sh ? Math.max(0, ...sh.rows.map((r) => r.cells.length)) : 0; };
    const colName = (ci) => { const hd = headerCells()[ci]; return hd ? `${colLetter(ci)}: ${hd}` : `Spalte ${colLetter(ci)}`; };

    // 1. Datei und Ziel
    const fileIn = h('input', { type: 'file', accept: '.xlsx,.xlsm,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet' });
    const fileMsg = h('div', { class: 'hint', 'aria-live': 'polite' }, 'Excel-Arbeitsmappe (.xlsx). Die erste Zeile mit Überschriften wird erkannt.');
    fileIn.addEventListener('change', async () => {
      const f = fileIn.files[0];
      if (!f) return;
      fill(fileMsg, 'Lese die Datei …');
      try {
        st.sheets = await readXlsx(f);
        st.fileName = f.name;
        st.sheet = Math.max(0, st.sheets.findIndex((x) => x.rows.length > 1));
        autoHeader(); autoMap();
        fill(fileMsg, `${f.name}: ${plural(st.sheets.length, 'Tabellenblatt', 'Tabellenblätter')} gelesen.`);
        invalidate(); drawStep2(); drawStep3();
      } catch (e) { st.sheets = null; fill(fileMsg, h('span', { class: 'form-error' }, e.message)); s2.hidden = s3.hidden = s4.hidden = true; }
    });
    const kindSel = select(kinds.map((k) => [k.key, `${k.icon} ${k.label}`]), st.kind, (v) => { st.kind = v; invalidate(); drawStep3(); }, { 'aria-label': 'Grundart' });
    const tenantSel = select([['', '– aus einer Spalte der Tabelle –'], ...tenants.map((t) => [t.id, `${t.name} (${t.id})`])], st.tenant, (v) => { st.tenant = v; invalidate(); drawStep3(); }, { 'aria-label': 'Schule' });
    const existSel = select([['skip', 'überspringen (nichts ändern)'], ['update', 'aktualisieren (nur gefüllte Spalten überschreiben)']], st.existing, (v) => { st.existing = v; invalidate(); }, { 'aria-label': 'Vorhandene Geräte' });
    const loanCb = h('input', { type: 'checkbox', checked: st.loanable, onchange: () => { st.loanable = loanCb.checked; invalidate(); } });
    const bookCb = h('input', { type: 'checkbox', checked: st.bookable, onchange: () => { st.bookable = bookCb.checked; invalidate(); } });
    s1.append(h('h2', null, '1. Datei und Ziel'),
      h('div', { class: 'form-grid' },
        h('div', { class: 'field full' }, h('label', null, 'Excel-Datei'), fileIn, fileMsg),
        field('Grundart', kindSel, 'Alle Zeilen werden Geräte dieser Grundart.'),
        field('Schule', tenantSel, 'Eine Schule für alle Zeilen – oder je Zeile aus einer Spalte (Kürzel, Kurzname oder Name).'),
        field('Bereits vorhandene Geräte', existSel, 'Erkannt an der Inventarnummer, ohne Inventarnummer an der Seriennummer (gleiche Grundart).'),
        h('div', { class: 'field' }, h('label', null, 'Neue Geräte sind'), h('label', { class: 'check' }, loanCb, 'ausleihbar'), h('label', { class: 'check' }, bookCb, 'reservierbar (Kalender)'))));

    function autoHeader() {
      const sh = sheet();
      if (!sh) return;
      const known = new Set(DEVICE_IMPORT_FIELDS.flatMap((f) => f.alias));
      const cand = sh.rows.slice(0, 20);
      const hit = cand.find((r) => r.cells.filter(Boolean).length >= 2 && r.cells.some((c) => known.has(normHead(c))));
      const any = cand.find((r) => r.cells.filter(Boolean).length >= 2);
      st.header = (hit || any || sh.rows[0] || { n: 1 }).n;
    }
    function autoMap() {
      st.map = {}; st.extra = new Set();
      const hd = headerCells().map(normHead);
      const used = new Set();
      for (const f of DEVICE_IMPORT_FIELDS) {
        let ci = hd.findIndex((x, i) => x && !used.has(i) && f.alias.includes(x));
        if (ci < 0) ci = hd.findIndex((x, i) => x && !used.has(i) && f.alias.some((a) => a.length >= 5 && x.startsWith(a)));
        if (ci >= 0) { st.map[f.key] = String(ci); used.add(ci); }
      }
      if (st.map.tenant !== undefined && tenants.length > 1) { st.tenant = ''; tenantSel.value = ''; }
    }

    // 2. Tabelle
    function drawStep2() {
      const sh = sheet();
      s2.hidden = !sh;
      if (!sh) return;
      const sheetSel = select(st.sheets.map((x, i) => [String(i), `${x.name} (${plural(Math.max(0, x.rows.length - 1), 'Zeile', 'Zeilen')})`]), String(st.sheet), (v) => { st.sheet = Number(v); autoHeader(); autoMap(); invalidate(); drawStep2(); drawStep3(); }, { 'aria-label': 'Tabellenblatt' });
      const headIn = h('input', { type: 'number', min: '1', max: '100000', value: String(st.header), class: 'num-in' });
      headIn.addEventListener('change', () => { const n = Number(headIn.value); if (n >= 1) { st.header = n; autoMap(); invalidate(); drawStep2(); drawStep3(); } });
      const n = colCount();
      const show = sh.rows.filter((r) => r.n >= st.header).slice(0, 6);
      fill(s2, h('h2', null, '2. Tabelle'),
        h('div', { class: 'form-grid' }, st.sheets.length > 1 ? field('Tabellenblatt', sheetSel) : null, field('Zeile mit den Überschriften', headIn, 'Darunter beginnen die Geräte.')),
        h('div', { class: 'table-wrap imp-preview' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Zeile'), Array.from({ length: n }, (_, i) => h('th', null, colLetter(i))))),
          h('tbody', null, show.map((r) => h('tr', { class: r.n === st.header ? 'imp-head' : '' }, h('td', { class: 'muted' }, String(r.n)), Array.from({ length: n }, (_, i) => h('td', null, r.cells[i] || '')))))),
          h('p', { class: 'hint' }, `Vorschau der ersten Zeilen ab der Überschrift (insgesamt ${plural(sh.rows.filter((r) => r.n > st.header).length, 'Datenzeile', 'Datenzeilen')}).`)));
    }

    // 3. Spalten zuordnen
    function drawStep3() {
      const sh = sheet();
      s3.hidden = !sh;
      if (!sh) return;
      const n = colCount();
      const opts = [['', '– nicht übernehmen –'], ...Array.from({ length: n }, (_, i) => [String(i), colName(i)])];
      const kind = kinds.find((k) => k.key === st.kind);
      const rows = DEVICE_IMPORT_FIELDS.filter((f) => f.key !== 'tenant' || !st.tenant).map((f) => {
        const sel = select(opts, st.map[f.key] ?? '', (v) => { if (v === '') delete st.map[f.key]; else st.map[f.key] = v; invalidate(); drawStep3(); }, { 'aria-label': f.label });
        const label = f.key === 'creator' && kind ? kind.creatorLabel : f.label;
        return field(label + (f.key === 'tenant' ? ' *' : ''), sel, f.hint || null);
      });
      const mapped = new Set(Object.values(st.map));
      const rest = Array.from({ length: n }, (_, i) => i).filter((i) => !mapped.has(String(i)) && (headerCells()[i] || sh.rows.some((r) => r.n > st.header && r.cells[i])));
      const extraBox = rest.length ? h('div', { class: 'field full' }, h('label', null, 'Weitere Spalten in die Bemerkung übernehmen'),
        h('div', { class: 'imp-extra' }, rest.map((i) => {
          const cb = h('input', { type: 'checkbox', checked: st.extra.has(i), onchange: () => { if (cb.checked) st.extra.add(i); else st.extra.delete(i); invalidate(); } });
          return h('label', { class: 'check' }, cb, colName(i));
        })), h('div', { class: 'hint' }, 'Z. B. IMEI, MDM-Name oder Bestellnummer – sie stehen dann als „Überschrift: Wert“ in der Bemerkung.')) : null;
      fill(s3, h('h2', null, '3. Spalten zuordnen'), h('div', { class: 'form-grid imp-map' }, rows, extraBox));
      s4.hidden = false;
      drawStep4();
    }

    function buildRows() {
      const sh = sheet();
      const hd = headerCells();
      const out = [];
      for (const r of sh.rows) {
        if (r.n <= st.header) continue;
        const get = (ci) => (ci === undefined || ci === '' ? '' : String(r.cells[Number(ci)] || '').trim());
        const row = { line: r.n };
        for (const f of DEVICE_IMPORT_FIELDS) {
          if (f.key === 'tenant' && st.tenant) continue;
          const v = get(st.map[f.key]);
          if (v) row[f.key] = v;
        }
        // leere Zeilen, Summen und Zwischenüberschriften überspringen: nötig ist eine Bezeichnung, ein Hersteller, eine Seriennummer oder eine Inventarnummer mit Ziffer
        if (!(row.title || row.serialNo || row.creator || /\d/.test(row.inv || ''))) continue;
        const extras = [...st.extra].sort((a, b) => a - b).map((ci) => { const v = get(ci); return v ? `${hd[ci] || 'Spalte ' + colLetter(ci)}: ${v}` : ''; }).filter(Boolean);
        if (extras.length) row.notes = [row.notes, ...extras].filter(Boolean).join('; ').slice(0, 1000);
        if (row.acquiredYear) { const m = /(19|20)\d{2}/.exec(row.acquiredYear); if (m) row.acquiredYear = m[0]; }
        out.push(row);
      }
      return out;
    }

    // 4. Prüfen und übernehmen
    const out = h('div', { 'aria-live': 'polite' });
    const skipCb = h('input', { type: 'checkbox', checked: st.skipErrors, onchange: () => { st.skipErrors = skipCb.checked; drawStep4(); } });
    async function send(dry) {
      const rows = buildRows();
      if (!rows.length) throw new Error('Keine Gerätezeilen gefunden: Bitte mindestens Inventarnummer, Bezeichnung, Hersteller oder Seriennummer zuordnen.');
      if (!st.tenant && st.map.tenant === undefined) throw new Error('Bitte eine Schule wählen oder die Spalte „Schule“ zuordnen.');
      return api('POST', '/api/admin/device-import', { kind: st.kind, tenant: st.tenant, existing: st.existing, loanable: st.loanable, bookable: st.bookable, skipErrors: st.skipErrors, dryRun: dry, rows });
    }
    function resultTable(r) {
      const list = (st.onlyErrors ? r.results.filter((x) => x.action === 'error') : r.results).slice(0, 400);
      const onlyCb = h('input', { type: 'checkbox', checked: st.onlyErrors, onchange: () => { st.onlyErrors = onlyCb.checked; drawStep4(); } });
      return [
        h('div', { class: 'tiles small' }, ['create', 'update', 'skip', 'error'].map((a) => h('div', { class: 'tile' + (a === 'error' && r.counts.error ? ' bad' : '') }, h('div', { class: 'lbl' }, { create: 'Neu', update: 'Aktualisieren', skip: 'Vorhanden, unverändert', error: 'Fehler' }[a]), h('div', { class: 'num' }, String(r.counts[a] || 0))))),
        r.counts.error ? h('label', { class: 'check' }, onlyCb, 'nur Zeilen mit Fehlern zeigen') : null,
        h('div', { class: 'table-wrap' }, h('table', { class: 'data imp-result' },
          h('thead', null, h('tr', null, h('th', null, 'Zeile'), h('th', null, 'Ergebnis'), h('th', null, 'Inventarnummer'), h('th', null, 'Schule'), h('th', null, 'Bezeichnung'), h('th', null, 'Seriennummer'), h('th', null, 'Hinweis'))),
          h('tbody', null, list.map((x) => h('tr', { class: 'act-' + x.action },
            h('td', { class: 'muted' }, String(x.line)), h('td', null, badge(IMPORT_ACTIONS[x.action][0], IMPORT_ACTIONS[x.action][1])),
            h('td', { class: 'mono' }, x.inv || (x.action === 'create' ? h('span', { class: 'muted' }, 'nach Muster') : '')),
            h('td', null, tName(x.tenant)), h('td', null, x.title || h('span', { class: 'muted' }, (kinds.find((k) => k.key === st.kind) || {}).label || '')), h('td', { class: 'mono' }, x.serialNo || ''), h('td', null, x.message || '')))))),
        r.results.length > list.length ? h('p', { class: 'hint' }, `Angezeigt: ${list.length} von ${r.results.length} Zeilen.`) : null];
    }
    function drawStep4() {
      if (!st.sheets) return;
      const c = st.check;
      const canImport = c && (c.counts.create + c.counts.update) > 0 && (c.ok || st.skipErrors);
      const checkBtn = h('button', { class: 'btn', type: 'button', onclick: async (ev) => {
        const b = ev.currentTarget; b.disabled = true;
        try { st.check = await send(true); st.done = null; } catch (e) { toast(e.message, true); } finally { b.disabled = false; drawStep4(); }
      } }, 'Prüfen (ohne zu speichern)');
      const importBtn = h('button', { class: 'btn primary', type: 'button', disabled: !canImport, onclick: async (ev) => {
        const b = ev.currentTarget;
        const n = st.check.counts.create + st.check.counts.update;
        if (!(await confirmBox('Geräte übernehmen?', `${plural(st.check.counts.create, 'Gerät wird', 'Geräte werden')} angelegt${st.check.counts.update ? `, ${plural(st.check.counts.update, 'Gerät', 'Geräte')} aktualisiert` : ''}${st.check.counts.error ? `; ${plural(st.check.counts.error, 'Zeile mit Fehler wird', 'Zeilen mit Fehlern werden')} übersprungen` : ''}.`, `${n} übernehmen`))) return;
        b.disabled = true;
        try { st.done = await send(false); st.check = null; toast(`${plural(st.done.created, 'Gerät', 'Geräte')} angelegt, ${st.done.updated} aktualisiert.`); } catch (e) { toast(e.message, true); b.disabled = false; }
        drawStep4();
      } }, 'Übernehmen');
      const parts = [h('h2', null, '4. Prüfen und übernehmen'),
        h('p', { class: 'muted' }, `${plural(buildRows().length, 'Gerätezeile', 'Gerätezeilen')} aus „${sheet().name}“. Erst prüfen, dann übernehmen – mit Fehlern wird nichts übernommen, außer Sie lassen fehlerhafte Zeilen überspringen.`),
        h('div', { class: 'toolbar' }, checkBtn, importBtn, h('label', { class: 'check' }, skipCb, 'Zeilen mit Fehlern überspringen'))];
      if (st.done) {
        const created = st.done.results.filter((x) => x.action === 'create' || x.action === 'update');
        parts.push(h('div', { class: 'notice ok' }, h('strong', null, 'Übernommen: '), `${plural(st.done.created, 'Gerät', 'Geräte')} angelegt, ${plural(st.done.updated, 'Gerät', 'Geräte')} aktualisiert. `,
          h('button', { class: 'btn small', type: 'button', onclick: () => downloadText('geraete-import-' + todayIso() + '.csv', 'Zeile;Ergebnis;Inventarnummer;Schule;Bezeichnung;Seriennummer\r\n' + created.map((x) => [x.line, IMPORT_ACTIONS[x.action][0], x.inv, tName(x.tenant), x.title, x.serialNo].map((v) => '"' + String(v ?? '').replace(/"/g, '""') + '"').join(';')).join('\r\n') + '\r\n') }, 'Inventarnummern als CSV'), ' ',
          h('a', { class: 'btn small', href: '#/bestand?' + qs({ type: st.kind }) }, 'Im Bestand ansehen')),
        resultTable(st.done));
      } else if (c) {
        parts.push(c.ok ? h('div', { class: 'notice ok' }, 'Prüfung ohne Fehler. ', (c.counts.create + c.counts.update) ? 'Sie können übernehmen.' : 'Es gibt nichts Neues zu übernehmen.')
          : h('div', { class: 'notice warn' }, `${plural(c.counts.error, 'Zeile hat', 'Zeilen haben')} Fehler. Korrigieren Sie die Datei oder die Zuordnung – oder lassen Sie diese Zeilen überspringen.`), resultTable(c));
      }
      fill(s4, ...parts);
    }
  }

  // ------------------------------------------------------------------ Schulträger: Administratoren
  // Wer hier steht, hat die Schulträger-Rechte. Einträge aus den Einstellungen (Auth.Ad.AdminGroupDn, Auth.Ad.AdminUsers) sind fest (nur dort änderbar);
  // über die Oberfläche kommen AD-Sicherheitsgruppen oder einzelne AD-Konten dazu.
  async function viewAdmins(box) {
    const st = { type: 'adgroup', seq: 0, q: '' };
    const listBox = h('div');
    const addBox = h('div');
    const setupBox = h('div');
    box.append(h('h1', null, 'Administratoren des Schulträgers'),
      h('p', { class: 'lead' }, 'Wer hier eingetragen ist, darf alle Schulen, alle Einstellungen und diese Liste verwalten. Am besten tragen Sie eine kleine, eigene AD-Sicherheitsgruppe ein – dann genügt später die Gruppenpflege im AD. Änderungen gelten ab der nächsten Anmeldung der betroffenen Personen.'),
      setupBox, listBox, addBox);
    // Temporäres Einrichtungskonto (ab 17.1): Zustand und „Einrichtung abschließen“
    (async () => {
      let s;
      try { s = await api('GET', '/api/setup'); } catch { return; }
      if (!s || !s.exists || s.state === 'skipped') return;
      if (s.state === 'open') {
        setupBox.append(h('div', { class: 'notice warn' },
          h('strong', null, 'Temporäres Einrichtungskonto „' + s.sam + '“ ist offen'),
          h('p', null, joinNice([s.usable ? 'gültig bis ' + fmtDateTime(s.expiresAt) : 'abgelaufen seit ' + fmtDateTime(s.expiresAt), s.lastLogin ? 'zuletzt angemeldet ' + fmtDateTime(s.lastLogin) : 'noch nie angemeldet', s.mustChange ? 'Einmalkennwort noch nicht geändert' : ''])),
          h('p', null, 'Es wird automatisch geschlossen, sobald sich ein Schulträger-Administrator anmeldet: ein lokales Konto mit dieser Rolle (Benutzerkonten), ein hier eingetragenes AD-Konto bzw. eine AD-Gruppe oder ein Konto aus Auth.Ad.AdminUsers/AdminGroupDn. Legen Sie vorher mindestens einen solchen Zugang an und prüfen Sie die Anmeldung.'),
          h('p', null, h('button', { class: 'btn small danger', type: 'button', onclick: closeSetupAccount }, 'Einrichtung abschließen'))));
      } else {
        setupBox.append(h('p', { class: 'muted' }, 'Temporäres Einrichtungskonto „' + s.sam + '“: geschlossen ' + joinNice([fmtDateTime(s.closedAt), s.closedBy ? 'durch ' + s.closedBy : '', s.closedReason])));
      }
    })();
    let me = '';
    let maxMembers = 50;
    let adMode = true;

    async function loadList() {
      let d;
      try { d = await api('GET', '/api/admin/admins'); } catch (e) { clear(listBox); listBox.append(errorBox(e)); return; }
      me = String(d.me || '').toLowerCase(); maxMembers = d.maxMembers; adMode = d.adMode;
      clear(listBox);
      const err = h('div', { class: 'form-error', role: 'alert' });
      const entryRow = (en) => {
        const isGroup = en.type === 'adgroup';
        const members = en.members || [];
        const mine = isGroup ? members.some((m) => String(m.sam).toLowerCase() === me) : String(en.key).toLowerCase() === me;
        let membersCell = null;
        if (isGroup) {
          if (en.memberError) membersCell = h('span', { class: 'muted' }, en.memberError);
          else membersCell = h('details', { class: 'members' },
            h('summary', null, members.length ? `${members.length}${en.membersMore ? '+' : ''} ${members.length === 1 && !en.membersMore ? 'Mitglied' : 'Mitglieder'}` : 'Keine Mitglieder'),
            members.length ? h('ul', null, members.map((m) => h('li', null, m.name, m.name !== m.sam ? h('small', null, ' ' + m.sam) : null)), en.membersMore ? h('li', { class: 'muted' }, '… und weitere') : null) : null);
        }
        return h('tr', null,
          h('td', null, h('span', { class: 'ic', 'aria-hidden': 'true' }, isGroup ? '👥' : '👤'), ' ', h('strong', null, en.label),
            mine ? [' ', badge('Sie', 'ok')] : null,
            h('span', { class: 'sub' + (isGroup ? ' mono' : '') }, isGroup ? en.detail : (en.detail && en.detail !== en.label ? en.detail : ''))),
          h('td', null, badge(isGroup ? 'Sicherheitsgruppe' : en.source === 'local' ? 'Lokales Konto' : 'Einzelnes Konto')),
          h('td', null, membersCell || h('span', { class: 'muted' }, '–')),
          h('td', null, en.source === 'config'
            ? [badge('Einstellungen'), h('span', { class: 'sub' }, 'Einstellungen → Active Directory')]
            : en.source === 'local'
              ? [badge('Benutzerkonten', 'ok'), h('span', { class: 'sub' }, joinNice([en.addedBy ? 'von ' + en.addedBy : '', en.addedAt ? fmtDateTime(en.addedAt) : '']))]
              : [badge('Weboberfläche', 'ok'), h('span', { class: 'sub' }, joinNice([en.addedBy ? 'von ' + en.addedBy : '', en.addedAt ? fmtDateTime(en.addedAt) : '']))]),
          h('td', { class: 'actions' }, en.source === 'config' ? null : en.source === 'local'
            ? h('a', { class: 'btn small', href: '#/benutzerkonten?q=' + encodeURIComponent(en.key) }, 'Bearbeiten')
            : h('button', { class: 'btn small danger', type: 'button', onclick: () => removeEntry(en, err) }, 'Entfernen')));
      };
      add(listBox, [h('h2', null, `Aktuelle Administratoren (${d.entries.length})`),
        d.adMode ? null : h('div', { class: 'notice' }, h('strong', null, 'Kein Active Directory eingerichtet: '), 'Schulträger-Administratoren sind lokale Konten mit der Rolle „Schulträger-Administration“ – anlegen unter ', h('a', { href: '#/benutzerkonten' }, 'Benutzerkonten'), '. AD-Konten und -Gruppen lassen sich hier eintragen, sobald das AD unter Einstellungen eingerichtet ist.'),
        d.entries.length
          ? h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
            h('thead', null, h('tr', null, h('th', null, 'Wer'), h('th', null, 'Art'), h('th', null, 'Mitglieder'), h('th', null, 'Eingetragen'), h('th', null, ''))),
            h('tbody', null, d.entries.map(entryRow))))
          : h('div', { class: 'card' }, emptyBox('Noch niemand eingetragen.')),
        err]);
    }

    async function removeEntry(en, err) {
      err.textContent = '';
      const who = en.type === 'adgroup' ? `Die Gruppe „${en.label}“` : `„${en.label}“`;
      const ok = await confirmBox('Administrator entfernen?', `${who} verliert die Schulträger-Rechte ab der nächsten Anmeldung. Laufende Sitzungen anderer Administratoren werden beendet.`, 'Entfernen', true);
      if (!ok) return;
      try {
        const r = await api('DELETE', '/api/admin/admins/' + encodeURIComponent(en.id), {});
        toast(r.loggedOut ? `Entfernt. ${r.loggedOut} laufende ${r.loggedOut === 1 ? 'Sitzung wurde' : 'Sitzungen wurden'} beendet.` : 'Entfernt.');
        await loadList(); runSearch();
      } catch (e) { err.textContent = e.message; }
    }

    // ---- Hinzufügen
    const qIn = h('input', { type: 'search', class: 'grow', autocomplete: 'off', spellcheck: 'false', 'aria-label': 'Suchbegriff', oninput: debounce(() => { st.q = qIn.value; runSearch(); }, 300) });
    const results = h('div', { class: 'results-list' });
    const addErr = h('div', { class: 'form-error', role: 'alert' });
    const tabs = h('div', { class: 'tabs', role: 'tablist' });
    const hint = h('p', { class: 'muted' });
    function drawTabs() {
      clear(tabs);
      [['adgroup', 'AD-Sicherheitsgruppe'], ['user', 'Einzelnes AD-Konto']].forEach(([id, label]) => tabs.append(h('button', { type: 'button', role: 'tab', 'aria-selected': st.type === id ? 'true' : 'false',
        onclick: () => { st.type = id; st.q = ''; qIn.value = ''; addErr.textContent = ''; drawTabs(); runSearch(); qIn.focus(); } }, label)));
      qIn.placeholder = st.type === 'adgroup' ? 'Gruppenname suchen (mind. 2 Zeichen) …' : 'Name oder Anmeldename suchen (mind. 2 Zeichen) …';
      qIn.setAttribute('aria-label', st.type === 'adgroup' ? 'Gruppe suchen' : 'Konto suchen');
      hint.textContent = st.type === 'adgroup'
        ? `Alle Mitglieder der Gruppe (auch verschachtelt) werden Administratoren. Erlaubt sind nur Sicherheitsgruppen mit höchstens ${maxMembers} Mitgliedern.`
        : 'Das Konto muss im Active Directory aktiv sein. Es wird sofort bei der nächsten Anmeldung Administrator.';
    }
    async function runSearch() {
      const my = ++st.seq;
      const q = st.q.trim();
      if (q.length < 2) { clear(results); results.append(h('p', { class: 'muted' }, 'Geben Sie mindestens zwei Zeichen ein.')); return; }
      try {
        const d = await api('GET', '/api/admin/admins/search?' + qs({ type: st.type, q }));
        if (my !== st.seq) return;
        clear(results);
        if (!d.results.length) { results.append(h('div', { class: 'empty' }, st.type === 'adgroup' ? 'Keine Gruppe gefunden.' : 'Kein Konto gefunden.')); return; }
        add(results, [h('ul', { class: 'pick' }, d.results.map((r) => h('li', null,
          h('span', { class: 'ic', 'aria-hidden': 'true' }, r.type === 'adgroup' ? '👥' : '👤'),
          h('span', { class: 'who' }, h('strong', null, r.label), h('small', null, r.detail)),
          r.present ? badge(r.present === 'config' ? 'in der Konfiguration' : 'bereits eingetragen', 'ok')
            : h('button', { class: 'btn small primary', type: 'button', onclick: () => addEntry(r) }, 'Hinzufügen')))),
        d.more ? h('p', { class: 'muted' }, 'Weitere Treffer vorhanden – bitte den Suchbegriff genauer fassen.') : null]);
      } catch (e) { if (my === st.seq) { clear(results); results.append(errorBox(e)); } }
    }
    async function addEntry(r) {
      addErr.textContent = '';
      const text = r.type === 'adgroup'
        ? `Alle Mitglieder der Gruppe „${r.label}“ erhalten bei der nächsten Anmeldung Zugriff auf alle Schulen und alle Einstellungen.`
        : `„${r.label}“ (${r.key}) erhält bei der nächsten Anmeldung Zugriff auf alle Schulen und alle Einstellungen.`;
      if (!await confirmBox('Als Administrator eintragen?', text, 'Eintragen')) return;
      try {
        await api('POST', '/api/admin/admins', { type: r.type, key: r.key });
        toast(`„${r.label}“ ist jetzt Administrator.`);
        await loadList(); runSearch();
      } catch (e) { addErr.textContent = e.message; }
    }
    function browseDirectory() {
      const isGroup = st.type === 'adgroup';
      dirBrowse({
        pick: isGroup ? 'group' : 'user', start: '',
        onPick: (it) => { addEntry({ type: st.type, key: isGroup ? it.dn : it.sam, label: it.name }); },
      });
    }
    addBox.append(h('h2', null, 'Administrator hinzufügen'),
      h('div', { class: 'card' }, tabs, hint, h('div', { class: 'toolbar' }, qIn,
        h('button', { class: 'btn', type: 'button', id: 'admin-dir-browse', onclick: browseDirectory }, 'Verzeichnis durchsuchen …')), results, addErr));
    await loadList();
    drawTabs();
    runSearch();
  }

  // ------------------------------------------------------------------ Schulträger: Benutzerkonten (lokale Konten, ab 18.0)
  // Konten ohne Active Directory: anlegen, bearbeiten (Name, Mail, Rolle, Schule), sperren/entsperren, Kennwort zurücksetzen, löschen.
  // Erzeugte Kennwörter zeigt der Server genau einmal an; gespeichert wird nur ein Hash.
  const LOCAL_ROLE_LABEL = { user: 'Schülerin/Schüler', teacher: 'Lehrkraft', admin: 'Schulträger-Administration' };
  function showOncePassword(title, sam, pw, note) {
    const code = h('code', { class: 'pw-once' }, pw);
    modal({
      title,
      body: h('div', null,
        h('p', null, 'Anmeldename: ', h('strong', { class: 'mono' }, sam)),
        h('p', null, 'Kennwort: ', code),
        h('p', { class: 'muted' }, note || 'Das Kennwort wird nur jetzt angezeigt und nirgends im Klartext gespeichert. Geben Sie es sicher weiter; bei der ersten Anmeldung muss es geändert werden.')),
      actions: [
        { label: 'Kopieren', onClick: async () => { try { await navigator.clipboard.writeText(pw); toast('Kennwort kopiert.'); } catch { toast('Kopieren nicht möglich – bitte abschreiben.', true); } } },
        { label: 'Fertig', kind: 'primary', onClick: (x) => x.close() },
      ],
    });
  }
  async function viewLocalAccounts(box, params) {
    const st = { q: (params && params.get('q')) || '', role: '', state: '', tenant: '', page: 1, seq: 0 };
    const head = h('div');
    const results = h('div');
    const tenants = (state.me.tenants || []);
    const tenantOpts = [['', 'Alle Schulen'], ...tenants.map((t) => [t.id, t.name])];
    const qIn = h('input', { type: 'search', value: st.q, placeholder: 'Name oder Anmeldename …', 'aria-label': 'Suche', autocomplete: 'off', oninput: debounce(() => { st.q = qIn.value; st.page = 1; load(); }, 300) });
    const roleSel = select([['', 'Alle Rollen'], ['admin', 'Schulträger-Administration'], ['teacher', 'Lehrkraft'], ['user', 'Schülerin/Schüler']], '', (v) => { st.role = v; st.page = 1; load(); }, { 'aria-label': 'Rolle' });
    const stateSel = select([['', 'Alle'], ['active', 'Nicht gesperrt'], ['mustchange', 'Kennwortwechsel offen'], ['locked', 'Gesperrt']], '', (v) => { st.state = v; st.page = 1; load(); }, { 'aria-label': 'Zustand' });
    const tenSel = select(tenantOpts, '', (v) => { st.tenant = v; st.page = 1; load(); }, { 'aria-label': 'Schule' });
    box.append(h('h1', null, 'Benutzerkonten'),
      h('p', { class: 'lead' }, 'Lokale Konten für Personen ohne AD-Konto (oder für den Betrieb ganz ohne Active Directory). Die Anmeldung erfolgt mit Anmeldename und Kennwort direkt in S.A.M. Rechte in einer Schule (z. B. Bibliotheksadmin) vergibt die Schule wie bei AD-Konten unter „Rechte & Benutzergruppen“.'),
      head,
      h('div', { class: 'toolbar' }, qIn, roleSel, stateSel, tenSel, h('div', { class: 'spacer' }, ''),
        h('button', { class: 'btn primary', type: 'button', onclick: () => accountDialog(null) }, '+ Konto anlegen')),
      results);
    let minPw = 12;
    let me = '';
    async function load() {
      const my = ++st.seq;
      try {
        const d = await api('GET', '/api/admin/accounts?' + qs({ q: st.q, role: st.role, state: st.state, tenant: st.tenant, page: st.page }));
        if (my !== st.seq) return;
        minPw = d.minPasswordLength || 12; me = String(d.me || '');
        const s = d.summary;
        fill(head, h('div', { class: 'tiles small' },
          h('div', { class: 'tile' }, h('div', { class: 'lbl' }, 'Lokale Konten'), h('div', { class: 'num' }, String(s.total))),
          h('div', { class: 'tile' }, h('div', { class: 'lbl' }, 'Schulträger-Administration'), h('div', { class: 'num' }, String(s.admins))),
          h('div', { class: 'tile' }, h('div', { class: 'lbl' }, 'Kennwortwechsel offen'), h('div', { class: 'num' }, String(s.mustChange))),
          h('div', { class: 'tile' }, h('div', { class: 'lbl' }, 'Gesperrt'), h('div', { class: 'num' }, String(s.locked)))),
          d.adEnabled ? null : h('div', { class: 'notice' }, h('strong', null, 'Kein Active Directory eingerichtet: '), 'Angemeldet wird nur mit diesen Konten. Sorgen Sie für mindestens zwei aktive Konten mit der Rolle „Schulträger-Administration“.'));
        clear(results);
        if (!d.items.length) { results.append(h('div', { class: 'card' }, emptyBox(st.q || st.role || st.state || st.tenant ? 'Keine passenden Konten.' : 'Noch keine lokalen Konten. Legen Sie das erste mit „+ Konto anlegen“ an.'))); return; }
        results.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Name'), h('th', null, 'Rolle'), h('th', null, 'Schule'), h('th', null, 'Zustand'), h('th', null, 'Letzte Anmeldung'), h('th', null, ''))),
          h('tbody', null, d.items.map((a) => h('tr', null,
            h('td', null, h('strong', null, a.displayName), a.sam === me ? [' ', badge('Sie', 'ok')] : null, h('span', { class: 'sub mono' }, a.sam), a.mail ? h('span', { class: 'sub' }, a.mail) : null),
            h('td', null, badge(LOCAL_ROLE_LABEL[a.role] || a.role, a.role === 'admin' ? 'warn' : '')),
            h('td', null, a.tenantName || (a.tenantId ? a.tenantId : h('span', { class: 'muted' }, '–'))),
            h('td', null, h('div', { class: 'badges' }, a.locked ? badge('gesperrt', 'bad') : badge('aktiv', 'ok'), a.mustChange && !a.locked ? badge('Kennwortwechsel offen', 'warn') : null,
              !a.hasPassword ? badge('kein Kennwort', 'bad') : null, a.openLoans ? badge(a.openLoans + ' ausgeliehen') : null)),
            h('td', null, a.lastLogin ? fmtDateTime(a.lastLogin) : h('span', { class: 'muted' }, 'noch nie')),
            h('td', { class: 'actions' },
              h('button', { class: 'btn small', type: 'button', onclick: () => accountDialog(a) }, 'Bearbeiten'),
              a.sam === me ? null : h('button', { class: 'btn small', type: 'button', onclick: () => resetDialog(a) }, 'Kennwort …'))))))),
        pager(results, d.total, d.page, d.pageSize, (p) => { st.page = p; load(); }));
      } catch (e) { if (my === st.seq) { clear(results); results.append(errorBox(e)); } }
    }
    function accountDialog(a) {
      const isNew = !a;
      const f = {
        sam: h('input', { type: 'text', maxlength: '64', value: a ? a.sam : '', autocomplete: 'off', spellcheck: 'false', disabled: !isNew, placeholder: 'z. B. m.mustermann' }),
        displayName: h('input', { type: 'text', maxlength: '200', value: a ? a.displayName : '', placeholder: 'Vorname Nachname' }),
        mail: h('input', { type: 'email', maxlength: '254', value: a && a.mail ? a.mail : '' }),
        role: select([['teacher', 'Lehrkraft'], ['user', 'Schülerin/Schüler'], ['admin', 'Schulträger-Administration']], a ? a.role : 'teacher', () => syncTenant()),
        tenant: select([['', '– keine Schule –'], ...tenants.map((t) => [t.id, t.name])], a && a.tenantId ? a.tenantId : (state.me.actingTenant && state.me.actingTenant !== 'all' ? state.me.actingTenant : ''), null),
        pwMode: select([['gen', 'Kennwort erzeugen (wird einmal angezeigt)'], ['set', 'Kennwort selbst festlegen']], 'gen', () => syncPw()),
        pw: h('input', { type: 'password', autocomplete: 'new-password', minlength: String(minPw) }),
        mustChange: h('input', { type: 'checkbox', checked: true }),
      };
      f.role.value = a ? a.role : 'teacher';
      const tenantHint = h('div', { class: 'hint' });
      const pwRow = field('Kennwort', f.pw, `Mindestens ${minPw} Zeichen, ohne den Anmeldenamen.`);
      const mcRow = h('label', { class: 'check' }, f.mustChange, ' Kennwort bei der ersten Anmeldung ändern');
      function syncTenant() { tenantHint.textContent = f.role.value === 'admin' ? 'Bei der Schulträger-Administration optional (Zugriff auf alle Schulen).' : 'Pflicht: Die Person gehört zu dieser Schule.'; }
      function syncPw() { const own = f.pwMode.value === 'set'; pwRow.hidden = !own; mcRow.hidden = !own; }
      syncTenant(); syncPw();
      const body = h('div', { class: 'form-grid' },
        field('Anmeldename', f.sam, isNew ? 'Kleinbuchstaben a–z, Ziffern, Punkt, Binde- und Unterstrich; 2–64 Zeichen. Lässt sich später nicht ändern.' : 'Lässt sich nicht ändern.'),
        field('Anzeigename', f.displayName),
        field('E-Mail (optional)', f.mail, 'Für Benachrichtigungen (Fälligkeit, Vormerkungen).'),
        field('Rolle', f.role),
        h('div', { class: 'field' }, h('label', null, 'Schule'), f.tenant, tenantHint),
        isNew ? field('Kennwort', f.pwMode) : null,
        isNew ? pwRow : null, isNew ? mcRow : null);
      modal({
        title: isNew ? 'Lokales Konto anlegen' : 'Konto bearbeiten: ' + a.sam,
        body,
        actions: [
          ...(!isNew && a.sam !== me ? [
            { label: 'Löschen …', kind: 'danger', onClick: async (x) => { x.close(); await removeAccount(a); } },
            { label: a.locked ? 'Entsperren' : 'Sperren …', onClick: async (x) => { x.close(); await toggleLock(a); } },
          ] : []),
          { label: 'Abbrechen', onClick: (x) => x.close() },
          { label: isNew ? 'Anlegen' : 'Speichern', kind: 'primary', onClick: async (x) => {
            const payload = { displayName: f.displayName.value.trim(), mail: f.mail.value.trim(), role: f.role.value, tenantId: f.tenant.value };
            if (isNew) {
              payload.sam = f.sam.value.trim().toLowerCase();
              if (f.pwMode.value === 'set') {
                if (f.pw.value.length < minPw) throw new Error(`Das Kennwort muss mindestens ${minPw} Zeichen lang sein.`);
                payload.password = f.pw.value; payload.mustChange = f.mustChange.checked;
              }
              const r = await api('POST', '/api/admin/accounts', payload);
              x.close();
              if (r.warning) toast(r.warning, true);
              if (r.password) showOncePassword('Konto angelegt', r.account.sam, r.password); else toast(`Konto „${r.account.sam}“ angelegt.`);
            } else {
              const r = await api('PUT', '/api/admin/accounts/' + encodeURIComponent(a.sam), payload);
              x.close();
              toast(r.sessionsEnded ? `Gespeichert. ${r.sessionsEnded} laufende Sitzung(en) beendet.` : 'Gespeichert.');
            }
            load();
          } },
        ],
      });
      (isNew ? f.sam : f.displayName).focus();
    }
    function resetDialog(a) {
      const mode = select([['gen', 'Neues Kennwort erzeugen (wird einmal angezeigt)'], ['set', 'Kennwort selbst festlegen']], 'gen', () => sync());
      const pw = h('input', { type: 'password', autocomplete: 'new-password', minlength: String(minPw) });
      const mc = h('input', { type: 'checkbox', checked: true });
      const pwRow = field('Neues Kennwort', pw, `Mindestens ${minPw} Zeichen, ohne den Anmeldenamen.`);
      const mcRow = h('label', { class: 'check' }, mc, ' Kennwort bei der nächsten Anmeldung ändern');
      const sync = () => { const own = mode.value === 'set'; pwRow.hidden = !own; mcRow.hidden = !own; };
      sync();
      modal({
        title: 'Kennwort zurücksetzen: ' + a.sam,
        body: h('div', null, h('p', { class: 'muted' }, 'Das bisherige Kennwort gilt danach nicht mehr; laufende Sitzungen des Kontos werden beendet.'), field('Art', mode), pwRow, mcRow),
        actions: [
          { label: 'Abbrechen', onClick: (x) => x.close() },
          { label: 'Zurücksetzen', kind: 'primary', onClick: async (x) => {
            const payload = {};
            if (mode.value === 'set') { if (pw.value.length < minPw) throw new Error(`Das Kennwort muss mindestens ${minPw} Zeichen lang sein.`); payload.password = pw.value; payload.mustChange = mc.checked; }
            const r = await api('POST', '/api/admin/accounts/' + encodeURIComponent(a.sam) + '/password', payload);
            x.close();
            if (r.password) showOncePassword('Neues Kennwort', a.sam, r.password); else toast('Kennwort gesetzt.');
            load();
          } },
        ],
      });
    }
    async function toggleLock(a) {
      const lock = !a.locked;
      if (lock && !(await confirmBox('Konto sperren?', `„${a.displayName}“ (${a.sam}) kann sich danach nicht mehr anmelden; laufende Sitzungen enden sofort. Ausleihen und Daten bleiben erhalten.`, 'Sperren', true))) return;
      try { await api('PUT', '/api/admin/accounts/' + encodeURIComponent(a.sam), { locked: lock }); toast(lock ? 'Konto gesperrt.' : 'Konto entsperrt.'); load(); } catch (e) { toast(e.message, true); }
    }
    async function removeAccount(a) {
      if (!(await confirmBox('Konto löschen?', `„${a.displayName}“ (${a.sam}) wird gelöscht. Frühere Ausleihen bleiben als „(Konto gelöscht)“ ohne Namen erhalten, Vormerkungen und künftige Reservierungen entfallen. Das lässt sich nicht rückgängig machen.`, 'Löschen', true))) return;
      try { await api('DELETE', '/api/admin/accounts/' + encodeURIComponent(a.sam), {}); toast('Konto gelöscht.'); load(); } catch (e) { toast(e.message, true); }
    }
    await load();
  }

  // ------------------------------------------------------------------ Schulträger: Protokoll
  async function viewAudit(box) {
    const st = { q: '', page: 1, seq: 0 };
    const results = h('div');
    const qIn = h('input', { type: 'search', placeholder: 'Benutzer, Aktion oder Inventarnummer …', 'aria-label': 'Suche', autocomplete: 'off', oninput: debounce(() => { st.q = qIn.value; st.page = 1; load(); }, 300) });
    box.append(h('h1', null, 'Protokoll'), h('div', { class: 'toolbar' }, qIn), results);
    async function load() {
      const my = ++st.seq;
      try {
        const d = await api('GET', '/api/admin/audit?' + qs({ q: st.q, page: st.page }));
        if (my !== st.seq) return;
        clear(results);
        if (!d.items.length) { results.append(h('div', { class: 'card' }, emptyBox('Keine Einträge.'))); return; }
        results.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Zeit'), h('th', null, 'Benutzer'), h('th', null, 'Aktion'), h('th', null, 'Objekt'), h('th', null, 'Schule'), h('th', null, 'Details'))),
          h('tbody', null, d.items.map((a) => h('tr', null, h('td', null, fmtDateTime(a.ts)), h('td', null, a.actor), h('td', { class: 'mono' }, a.action), h('td', { class: 'mono' }, a.target || ''), h('td', null, a.tenantId || ''), h('td', { class: 'mono' }, a.details === '{}' ? '' : a.details)))))),
        pager(results, d.total, d.page, d.pageSize, (p) => { st.page = p; load(); }));
      } catch (e) { clear(results); results.append(errorBox(e)); }
    }
    load();
  }

  // ================================================================== Version 5: Benachrichtigungen, Benutzer, Statistik
  const schoolOf = () => (isAdmin() ? writeTenant() : state.me.tenantId);
  // Pfad mit ?tenant= für die Schulträger-Administration (Schulpersonal arbeitet immer in der eigenen Schule)
  const tenantPath = (tenant) => (path, extra) => { const q = qs(Object.assign({ tenant: isAdmin() ? tenant : '' }, extra || {})); return q ? path + '?' + q : path; };
  const needSchool = (box, title) => {
    box.append(h('h1', null, title), h('div', { class: 'card' }, emptyBox('Bitte wählen Sie oben zuerst eine Schule aus.')));
  };
  const MAIL_STATUS = { pending: ['wartet', 'warn'], sending: ['wird gesendet', 'warn'], sent: ['gesendet', 'ok'], failed: ['fehlgeschlagen', 'bad'], cancelled: ['abgebrochen', ''] };

  // ------------------------------------------------------------------ Stöbern ohne Anmeldung (Bibliotheksadmin, ab 16.5)
  // Ein/Aus für die Schule, Netze (trägt der Schulträger ein), eigene Adresse und die Gruppen, deren Medien Gäste sehen
  async function viewGuestSettings(box) {
    const tenant = schoolOf();
    if (!tenant) { needSchool(box, 'Stöbern ohne Anmeldung'); return; }
    const P = tenantPath(tenant);
    const out = h('div', { class: 'guest-admin' });
    box.append(h('h1', null, 'Stöbern ohne Anmeldung'),
      h('p', { class: 'muted' }, 'Im Netz der Schule kann dann jede Person ohne Anmeldung im Bestand stöbern – zum Beispiel am Bibliotheksrechner oder auf einem Tablet. Gäste sehen nur Bücher, Zeitschriften und CDs aus den Gruppen, die Sie unten freigeben. Namen, Ausleihen und Vormerkungen bleiben verborgen; zum Vormerken melden sich alle wie gewohnt an.'),
      out);
    const isLoop = (ip) => /^127\./.test(ip || '') || ip === '::1';
    async function toggleGroup(g, on, cb) {
      cb.disabled = true;
      try {
        const cur = await api('GET', '/api/groups/' + encodeURIComponent(g.id)); // Name und Beschreibung unverändert mitschicken
        await api('PUT', '/api/groups/' + encodeURIComponent(g.id), { name: cur.name, description: cur.description || '', guestBrowse: on });
        toast(on ? `„${g.name}“ ist jetzt ohne Anmeldung zu sehen.` : `„${g.name}“ ist ohne Anmeldung nicht mehr zu sehen.`);
        render(await api('GET', P('/api/school/guest')));
      } catch (e) { toast(e.message, true); cb.checked = !on; cb.disabled = false; }
    }
    function render(d) {
      clear(out);
      const nets = d.subnets || [];
      const live = d.enabled && d.active && nets.length > 0;
      // 1) Ein/Aus
      const sw = h('input', { type: 'checkbox', role: 'switch', checked: !!d.enabled });
      sw.addEventListener('change', async () => {
        sw.disabled = true;
        try {
          const r = await api('PUT', P('/api/school/guest'), { enabled: sw.checked });
          toast(r.enabled ? 'Stöbern ohne Anmeldung ist eingeschaltet.' : 'Stöbern ohne Anmeldung ist ausgeschaltet.');
          render(r);
        } catch (e) { toast(e.message, true); sw.checked = !sw.checked; sw.disabled = false; }
      });
      const warns = [];
      if (!d.active) warns.push(h('div', { class: 'notice warn' }, 'Die Schule ist inaktiv. Solange sie inaktiv ist, ist Stöbern ohne Anmeldung nicht möglich.'));
      if (!nets.length) {
        warns.push(h('div', { class: 'notice warn' }, h('strong', null, 'Für die Schule ist noch kein Netz eingetragen. '),
          'Das Netz trägt die Schulträger-Administration unter „Schulträger → Schulen → Bearbeiten“ ein. Bis dahin wirkt die Einstellung nicht.',
          isAdmin() ? h('p', null, h('a', { class: 'btn small', href: '#/schulen' }, 'Zu den Schulen')) : null));
      }
      if (d.enabled && nets.length && !d.visibleWorks) warns.push(h('div', { class: 'notice warn' }, 'Eingeschaltet, aber Gäste sehen noch keine Titel: Geben Sie unten mindestens eine Gruppe mit Büchern, Zeitschriften oder CDs frei.'));
      const typeLine = (d.types || []).map((t) => `${nf(t.n)} ${t.n === 1 ? (TYPES[t.key] || t.key) : (TYPES_PL[t.key] || t.key)}`).join(', ');
      out.append(h('section', { class: 'card' },
        h('h2', null, 'Für diese Schule'),
        h('label', { class: 'check big-switch' }, sw, h('span', null, h('strong', null, 'Stöbern ohne Anmeldung einschalten'), h('span', { class: 'sub' }, 'Wirkt sofort für alle Geräte im Netz der Schule.'))),
        h('div', { class: 'tiles small' },
          h('div', { class: 'tile' }, h('div', { class: 'lbl' }, 'Zustand'), h('div', { class: 'num' }, live ? badge('aktiv', 'ok') : badge('nicht aktiv'))),
          h('div', { class: 'tile' }, h('div', { class: 'lbl' }, 'Freigegebene Titel'), h('div', { class: 'num' }, nf(d.visibleWorks || 0)), typeLine ? h('div', { class: 'sub' }, typeLine) : null)),
        warns));
      // 2) Netze und eigenes Gerät
      let where;
      if (!d.clientIp) where = badge('Adresse unbekannt');
      else if (d.clientInSubnet) where = badge('im Netz der Schule', 'ok');
      else if (d.clientOtherSchool) where = badge('im Netz der Schule ' + d.clientOtherSchool, 'warn');
      else where = badge('nicht im Netz der Schule');
      out.append(h('section', { class: 'card' },
        h('h2', null, 'Netze der Schule'),
        nets.length ? h('div', { class: 'chips' }, nets.map((n) => h('span', { class: 'chip mono' }, n))) : h('p', { class: 'muted' }, 'Kein Netz eingetragen.'),
        h('p', { class: 'hint' }, 'Die Netze trägt die Schulträger-Administration ein (Schulträger → Schulen → Bearbeiten).'),
        h('p', null, 'Ihr Gerät: ', h('span', { class: 'mono' }, d.clientIp || '–'), ' ', where),
        isLoop(d.clientIp) && !d.trustProxy ? h('div', { class: 'notice warn' }, 'Der Server sieht als Adresse Ihres Geräts die eigene Adresse (127.0.0.1). Läuft S.A.M. hinter nginx, muss in den Einstellungen „Server.TrustProxy“ eingeschaltet sein – sonst kann S.A.M. das Netz der Schule nicht erkennen.') : null));
      // 3) Gruppen
      const canEdit = can('groups.manage');
      const groups = d.groups || [];
      const sec = h('section', { class: 'card' }, h('h2', null, 'Welche Medien Gäste sehen'),
        h('p', { class: 'muted' }, 'Gäste sehen die Bücher, Zeitschriften und CDs der Gruppen mit Haken. Medien ohne Gruppe und Geräte (z. B. Tablets) erscheinen ohne Anmeldung nie. Ein Medium gehört zu höchstens einer Gruppe – Medien ordnen Sie im Bestand zu (mehrere auswählen → „Gruppe zuordnen“).'));
      if (!groups.length) {
        sec.append(emptyBox('Die Schule hat noch keine Gruppen. Legen Sie unter „Medien → Gruppen & Sets“ eine Gruppe an, z. B. „Freihandbestand“, und ordnen Sie ihr Medien zu.'),
          h('p', null, h('a', { class: 'btn', href: '#/gruppen' }, 'Zu den Gruppen')));
      } else {
        sec.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Ohne Anmeldung zeigen'), h('th', null, 'Gruppe'), h('th', null, 'Bücher, Zeitschriften, CDs'), h('th', null, 'Medien gesamt'))),
          h('tbody', null, groups.map((g) => {
            const id = 'gg' + (++state.seq);
            const cb = h('input', { id, type: 'checkbox', checked: !!g.guestBrowse, disabled: !canEdit });
            cb.addEventListener('change', () => toggleGroup(g, cb.checked, cb));
            return h('tr', null,
              h('td', null, cb),
              h('td', null, h('label', { for: id }, h('strong', null, g.name)), h('span', { class: 'sub mono' }, g.code)),
              h('td', null, nf(g.mediaCount || 0), g.guestBrowse && !g.mediaCount ? [' ', badge('nichts zu sehen', 'warn')] : null),
              h('td', null, nf(g.memberCount || 0)));
          })))));
      }
      out.append(sec);
    }
    render(await api('GET', P('/api/school/guest')));
  }

  // ------------------------------------------------------------------ Benachrichtigungen
  function mailEventDialog(ev, P, onSaved) {
    const enabled = h('input', { type: 'checkbox', checked: ev.enabled });
    const notify = ev.person ? h('input', { type: 'checkbox', checked: ev.notifyPerson }) : null;
    const recips = (ev.recipients || []).map((r) => ({ type: r.type, key: r.key, label: r.label }));
    const chips = h('div', { class: 'chips' });
    const recipLabel = (r) => (r.type === 'group' ? 'Gruppe: ' + r.label : r.label);
    function drawChips() {
      clear(chips);
      if (!recips.length) { chips.append(h('span', { class: 'muted' }, 'Keine weiteren Empfänger.')); return; }
      recips.forEach((r, i) => chips.append(h('span', { class: 'chip' }, recipLabel(r), ' ',
        h('button', { class: 'btn ghost small', type: 'button', 'aria-label': recipLabel(r) + ' entfernen', onclick: () => { recips.splice(i, 1); drawChips(); } }, '×'))));
    }
    function addRecip(r) {
      if (recips.some((x) => x.type === r.type && String(x.key).toLowerCase() === String(r.key).toLowerCase())) return;
      if (recips.length >= 30) { toast('Es sind höchstens 30 weitere Empfänger möglich.', true); return; }
      recips.push(r); drawChips();
    }
    drawChips();
    const picker = peoplePicker(P, true, (u) => addRecip({ type: 'user', key: u.sam, label: u.displayName }));
    const groupSel = select([['', '— Benutzergruppe wählen —']], '', null, { 'aria-label': 'Benutzergruppe hinzufügen' });
    const groupMap = new Map();
    api('GET', P('/api/perms/groups')).then((d) => (d.groups || []).forEach((g) => { groupMap.set(String(g.id), g.name); groupSel.append(h('option', { value: String(g.id) }, g.name)); })).catch(() => { /* ohne Gruppen weiterarbeiten */ });
    const addrIn = h('input', { type: 'email', maxlength: '254', placeholder: 'name@beispiel.de', 'aria-label': 'E-Mail-Adresse hinzufügen', autocomplete: 'off' });
    const addAddr = () => {
      const v = addrIn.value.trim();
      if (!v) return;
      if (!/^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/.test(v)) { toast('Das ist keine gültige Mail-Adresse.', true); return; }
      addRecip({ type: 'address', key: v, label: v }); addrIn.value = '';
    };
    addrIn.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); addAddr(); } });

    const pin = {};
    const fieldOf = {};
    const syncParams = () => { if (pin.weekday && pin.frequency) fieldOf.weekday.hidden = pin.frequency.value !== 'weekly'; };
    const paramFields = ev.params.map((p) => {
      const cur = ev.values && ev.values[p.key] !== undefined ? ev.values[p.key] : p.default;
      const el = p.type === 'int'
        ? h('input', { type: 'number', min: String(p.min), max: String(p.max), value: String(cur) })
        : select(p.options.map((o) => [o.value, o.label]), String(cur), syncParams);
      pin[p.key] = el;
      fieldOf[p.key] = field(p.label, el);
      return fieldOf[p.key];
    });
    syncParams();

    modal({
      title: ev.label, wide: true,
      body: h('div', { class: 'form-grid' },
        h('p', { class: 'muted full' }, ev.help),
        h('div', { class: 'field full' }, h('label', { class: 'check' }, enabled, 'Benachrichtigung ist eingeschaltet')),
        notify ? h('div', { class: 'field full' }, h('label', { class: 'check' }, notify, `Mail an die betroffene Person (${ev.person})`),
          h('div', { class: 'hint' }, 'Die Mail geht an die Adresse aus dem AD bzw. die unter „Benutzer“ zugeordnete Adresse. Personen ohne Adresse werden übersprungen.')) : null,
        paramFields,
        h('div', { class: 'field full' }, h('label', null, 'Weitere Empfänger'), chips,
          h('div', { class: 'recipadd' },
            h('div', null, h('small', { class: 'muted' }, 'Person aus dieser Schule'), picker.node),
            h('div', null, h('small', { class: 'muted' }, 'Benutzergruppe'), h('div', { class: 'inline' }, groupSel,
              h('button', { class: 'btn small', type: 'button', onclick: () => { if (groupSel.value) { addRecip({ type: 'group', key: groupSel.value, label: groupMap.get(groupSel.value) || 'Gruppe' }); groupSel.value = ''; } } }, 'Hinzufügen'))),
            h('div', null, h('small', { class: 'muted' }, 'Freie Adresse (z. B. Sekretariat)'), h('div', { class: 'inline' }, addrIn,
              h('button', { class: 'btn small', type: 'button', onclick: addAddr }, 'Hinzufügen')))))),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Speichern', kind: 'primary',
        onClick: async (x) => {
          const params = {};
          ev.params.forEach((p) => { params[p.key] = p.type === 'int' ? Number(pin[p.key].value) : pin[p.key].value; });
          await api('PUT', P('/api/mail/settings'), { event: ev.key, enabled: enabled.checked, notifyPerson: notify ? notify.checked : false, recipients: recips.map((r) => ({ type: r.type, key: r.key })), params });
          toast('Gespeichert.'); x.close(); onSaved();
        },
      }],
    });
  }

  function mailTestDialog() {
    const addr = h('input', { type: 'email', maxlength: '254', placeholder: 'leer = Adresse Ihres Kontos', autocomplete: 'off' });
    modal({
      title: 'Testmail senden',
      body: h('div', { class: 'form-grid' }, field('Empfänger', addr, 'Es wird eine einzelne Testmail verschickt, um die Einrichtung zu prüfen.', 'full')),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Senden', kind: 'primary',
        onClick: async (x) => {
          const r = await api('POST', '/api/mail/test', { address: addr.value.trim() });
          toast(r.pickup ? 'Testmail wurde als Datei im Pickup-Ordner abgelegt.' : `Testmail an ${r.address} gesendet.`); x.close();
        },
      }],
    });
  }

  async function viewMail(box) {
    const tenant = schoolOf();
    if (!tenant) { needSchool(box, 'Benachrichtigungen'); return; }
    const P = tenantPath(tenant);
    const st = { tab: 'events', status: '' };
    const tabs = h('div', { class: 'tabs', role: 'tablist' });
    const out = h('div');
    box.append(h('h1', null, 'Benachrichtigungen'),
      h('p', { class: 'muted' }, 'Legen Sie fest, bei welchen Ereignissen in dieser Schule eine Mail verschickt wird und an wen. Ohne Einstellung ist ein Ereignis ausgeschaltet. Die Mails sind reiner Text und werden im Hintergrund versendet.'),
      tabs, out);
    const drawTabs = () => {
      clear(tabs);
      [['events', 'Ereignisse'], ['outbox', 'Gesendete Mails']].forEach(([id, text]) =>
        tabs.append(h('button', { type: 'button', role: 'tab', 'aria-selected': st.tab === id ? 'true' : 'false', onclick: () => { st.tab = id; render(); } }, text)));
    };
    const recipSummary = (ev) => {
      const parts = [];
      if (ev.person && ev.notifyPerson) parts.push(ev.person);
      (ev.recipients || []).forEach((r) => parts.push(r.type === 'group' ? 'Gruppe ' + r.label : r.label));
      return parts.length ? parts.join(', ') : 'niemand';
    };
    const paramSummary = (ev) => ev.params.map((p) => {
      const v = ev.values ? ev.values[p.key] : undefined;
      if (v === undefined || v === null) return null;
      if (p.type === 'int') return `${p.label}: ${v}`;
      if (p.key === 'weekday' && ev.values.frequency !== 'weekly') return null;
      const o = p.options.find((x) => x.value === String(v));
      return `${p.label}: ${o ? o.label : v}`;
    }).filter(Boolean).join(' · ');

    async function renderEvents() {
      const d = await api('GET', P('/api/mail/settings'));
      const info = [];
      if (d.mode === 'Off') info.push(h('div', { class: 'notice warn' }, h('strong', null, 'Der Mail-Versand ist auf dem Server nicht eingerichtet. '), 'Sie können die Ereignisse schon festlegen, es werden aber keine Mails verschickt. Die Schulträger-Administration richtet den Versand in der Konfiguration ein (Abschnitt „Mail“).'));
      else if (d.pickup) info.push(h('div', { class: 'notice' }, h('strong', null, 'Testbetrieb: '), 'Mails werden nicht verschickt, sondern als .eml-Dateien im Pickup-Ordner des Servers abgelegt.'));
      else info.push(h('div', { class: 'notice' }, 'Absender: ', h('strong', null, d.from)));
      if (d.mode !== 'Off') {
        const q = d.queue || {};
        info.push(h('div', { class: 'tiles small' },
          h('div', { class: 'tile' }, h('div', { class: 'lbl' }, 'Wartende Mails'), h('div', { class: 'num' }, String(q.pending ?? 0))),
          h('div', { class: 'tile' }, h('div', { class: 'lbl' }, 'Gesendet (7 Tage)'), h('div', { class: 'num' }, String(q.sent7 ?? 0))),
          h('div', { class: 'tile' }, h('div', { class: 'lbl' }, 'Fehlgeschlagen (14 Tage)'), h('div', { class: 'num' }, String(q.failed ?? 0)), q.failed ? h('button', { class: 'btn small', type: 'button', onclick: () => { st.tab = 'outbox'; st.status = 'failed'; render(); } }, 'Anzeigen') : null)));
        if (d.runtime && d.runtime.lastError) info.push(h('div', { class: 'notice warn' }, 'Letzter Versandfehler: ', d.runtime.lastError));
      }
      if (d.usersWithoutAddress > 0) info.push(h('div', { class: 'notice' }, `${d.usersWithoutAddress} aktive Konten dieser Schule haben keine Mail-Adresse und bekommen deshalb keine Mails. `, h('a', { href: '#/benutzer' }, 'Adressen unter „Benutzer“ zuordnen')));
      add(out, [h('div', { class: 'toolbar' }, h('span', { class: 'muted grow' }, `Schule: ${d.tenantName}`),
        d.mode !== 'Off' ? h('button', { class: 'btn', type: 'button', onclick: mailTestDialog }, 'Testmail senden …') : null), info]);
      d.events.forEach((ev) => {
        const ps = paramSummary(ev);
        out.append(h('div', { class: 'card mailevent' },
          h('div', { class: 'mailevent-head' },
            h('div', null, h('strong', null, ev.label), ' ', badge(ev.enabled ? 'an' : 'aus', ev.enabled ? 'ok' : '')),
            h('button', { class: 'btn small', type: 'button', onclick: () => mailEventDialog(ev, P, render) }, 'Einstellen …')),
          h('p', { class: 'muted' }, ev.help),
          ev.enabled ? h('p', { class: 'mailsum' }, h('span', { class: 'muted' }, 'Empfänger: '), recipSummary(ev), ps ? h('span', { class: 'sub' }, ps) : null) : null));
      });
    }

    async function renderOutbox() {
      const sel = select([['', 'Alle'], ['pending', 'Wartend'], ['sent', 'Gesendet'], ['failed', 'Fehlgeschlagen']], st.status, (v) => { st.status = v; render(); }, { 'aria-label': 'Status' });
      out.append(h('div', { class: 'toolbar' }, h('label', { class: 'inlinelabel' }, 'Status ', sel), h('span', { class: 'muted' }, 'Die letzten 100 Mails dieser Schule. Gesendete Mails werden nach einiger Zeit automatisch gelöscht.')));
      const d = await api('GET', P('/api/mail/outbox', { status: st.status }));
      if (!d.mails.length) { out.append(h('div', { class: 'card' }, emptyBox('Keine Mails.'))); return; }
      const act = async (m, what) => {
        try { await api('POST', P(`/api/mail/outbox/${encodeURIComponent(m.id)}/${what}`), {}); toast(what === 'retry' ? 'Die Mail wird erneut versucht.' : 'Die Mail wurde abgebrochen.'); render(); } catch (e) { toast(e.message, true); }
      };
      out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, h('th', null, 'Erstellt'), h('th', null, 'Ereignis'), h('th', null, 'Empfänger'), h('th', null, 'Betreff'), h('th', null, 'Status'), h('th', null, ''))),
        h('tbody', null, d.mails.map((m) => {
          const [text, kind] = MAIL_STATUS[m.status] || [m.status, ''];
          return h('tr', null,
            h('td', null, fmtDateTime(m.createdAt)), h('td', null, m.eventLabel),
            h('td', null, m.toName || '', h('span', { class: 'sub mono' }, m.toAddr)), h('td', null, m.subject),
            h('td', null, badge(text, kind), m.status === 'sent' && m.sentAt ? h('span', { class: 'sub' }, fmtDateTime(m.sentAt)) : null,
              m.lastError ? h('span', { class: 'sub' }, m.lastError) : null, m.status === 'pending' && m.attempts ? h('span', { class: 'sub' }, `Versuch ${m.attempts}, nächster ${fmtDateTime(m.nextAttempt)}`) : null),
            h('td', { class: 'actions' },
              m.status === 'failed' ? h('button', { class: 'btn small', type: 'button', onclick: () => act(m, 'retry') }, 'Erneut senden') : null,
              m.status === 'pending' ? h('button', { class: 'btn small', type: 'button', onclick: () => act(m, 'cancel') }, 'Abbrechen') : null));
        })))));
    }

    async function render() {
      drawTabs(); clear(out);
      try { if (st.tab === 'events') await renderEvents(); else await renderOutbox(); } catch (e) { clear(out); out.append(errorBox(e)); }
    }
    await render();
  }

  // ------------------------------------------------------------------ Benutzer
  const USER_FILTERS = [['', 'Alle Konten'], ['withloans', 'Mit Ausleihen'], ['nomail', 'Ohne E-Mail'], ['missing', 'Nicht mehr im AD'], ['disabled', 'Deaktiviert']];

  function userDialog(u, P, onSaved) {
    const override = h('input', { type: 'email', maxlength: '254', value: u.mailOverride || '', placeholder: u.mail ? `leer = ${u.mail} (aus dem AD)` : 'name@beispiel.de', autocomplete: 'off' });
    const optout = h('input', { type: 'checkbox', checked: !!u.mailOptout });
    modal({
      title: u.displayName,
      body: h('div', { class: 'form-grid' },
        h('p', { class: 'muted full' }, `Konto: ${u.sam}`, u.mail ? ` · Adresse im AD: ${u.mail}` : ' · im AD ist keine Adresse hinterlegt'),
        field('Zugeordnete E-Mail', override, 'Hat Vorrang vor der Adresse aus dem AD – z. B. für Konten ohne Postfach. Leer lassen, um die AD-Adresse zu verwenden.', 'full'),
        h('div', { class: 'field full' }, h('label', { class: 'check' }, optout, 'Keine Benachrichtigungen an dieses Konto senden'))),
      actions: [{ label: 'Abbrechen', onClick: (x) => x.close() }, {
        label: 'Speichern', kind: 'primary',
        onClick: async (x) => {
          await api('PUT', P('/api/users/' + encodeURIComponent(u.sam)), { mailOverride: override.value.trim(), mailOptout: optout.checked });
          toast('Gespeichert.'); x.close(); onSaved();
        },
      }],
    });
  }

  function mailImportDialog(P, onDone) {
    const file = h('input', { type: 'file', accept: '.csv,.txt,text/csv' });
    const out = h('div', { 'aria-live': 'polite' });
    let text = '';
    file.addEventListener('change', async () => { text = file.files[0] ? await readFileText(file.files[0]) : ''; clear(out); });
    const show = (r) => {
      clear(out);
      out.append(h('p', null, r.dryRun ? 'Probelauf: ' : '', h('strong', null, `${r.updated} Adressen`), r.dryRun ? ' würden übernommen' : ' übernommen', r.unknown ? `, ${r.unknown} Konten nicht gefunden (andere Schule oder unbekannt)` : '', '.'));
      if (r.errors.length) out.append(h('ul', { class: 'plainlist form-error' }, r.errors.slice(0, 15).map((e) => h('li', null, `Zeile ${e.line}: ${e.message}`)), r.errors.length > 15 ? h('li', null, `… und ${r.errors.length - 15} weitere`) : null));
    };
    const run = async (dry) => {
      if (!text.trim()) throw new Error('Bitte wählen Sie zuerst eine CSV-Datei aus.');
      return api('POST', P('/api/users/mail-import'), { csv: text, dryRun: dry });
    };
    modal({
      title: 'E-Mail aus CSV übernehmen', wide: true,
      body: h('div', { class: 'form-grid' },
        h('p', { class: 'muted full' }, 'Die Datei braucht eine Kopfzeile mit den Spalten „Benutzername“ und „E-Mail“ (Trennzeichen Semikolon oder Komma). Es werden nur Konten dieser Schule geändert; vorhandene Zuordnungen werden überschrieben, leere Zeilen ignoriert.'),
        field('CSV-Datei', file, null, 'full'),
        h('div', { class: 'field full' }, h('button', { class: 'btn small', type: 'button', onclick: () => downloadText('e-mail-vorlage.csv', 'Benutzername;E-Mail\r\nmmustermann;max.mustermann@beispiel.de\r\n') }, 'Vorlage herunterladen')),
        h('div', { class: 'full' }, out)),
      actions: [{ label: 'Schließen', onClick: (x) => x.close() },
        { label: 'Prüfen (ohne zu speichern)', onClick: async () => { show(await run(true)); } },
        { label: 'Importieren', kind: 'primary', onClick: async () => { const r = await run(false); show(r); toast(`${r.updated} Adressen übernommen.`); onDone(); } }],
    });
  }

  // Restzeit bis zur Fälligkeit (Seite „Benutzer“)
  function remainBadge(due) {
    const n = daysUntil(due);
    if (n < 0) return badge(`${-n} ${-n === 1 ? 'Tag' : 'Tage'} überfällig`, 'bad');
    if (n === 0) return badge('heute fällig', 'warn');
    return badge(`noch ${n} ${n === 1 ? 'Tag' : 'Tage'}`, n <= 3 ? 'warn' : 'ok');
  }
  const isoToday = () => { const t = new Date(); return `${t.getFullYear()}-${String(t.getMonth() + 1).padStart(2, '0')}-${String(t.getDate()).padStart(2, '0')}`; };
  const isoPlusDays = (n) => { const t = new Date(); t.setDate(t.getDate() + n); return `${t.getFullYear()}-${String(t.getMonth() + 1).padStart(2, '0')}-${String(t.getDate()).padStart(2, '0')}`; };

  // Aufgeklappte Ausleihen eines Kontos: Medium, ausgegeben von/am, fällig am, Restzeit, Verlängern (Leihfrist oder Datum)
  async function userLoansPanel(u, P, box, onChanged) {
    fill(box, h('p', { class: 'muted' }, 'Lade Ausleihen …'));
    let d;
    try { d = await api('GET', P('/api/users/' + encodeURIComponent(u.sam) + '/loans')); } catch (e) { fill(box, errorBox(e)); return; }
    if (!d.loans.length) { fill(box, h('p', { class: 'muted' }, 'Keine offenen Ausleihen.')); return; }
    const rows = d.loans.map((l) => {
      const dueCell = h('td', { class: 'ul-due' });
      const actCell = h('td', { class: 'actions ul-act' });
      const draw = () => {
        fill(dueCell, h('strong', null, fmtDate(l.dueDate)), ' ', remainBadge(l.dueDate));
        clear(actCell);
        if (!d.canRenew) { actCell.append(h('span', { class: 'muted' }, '–')); return; }
        const date = h('input', { type: 'date', class: 'ul-date', min: isoToday(), max: isoPlusDays(365), value: l.dueDate, 'aria-label': `Neues Fälligkeitsdatum für ${l.title}` });
        const setBtn = h('button', { class: 'btn small', type: 'button', onclick: async (ev) => {
          const b = ev.currentTarget; if (!date.value || date.value === l.dueDate) { toast('Bitte ein anderes Datum wählen.', true); return; }
          b.disabled = true;
          try { const r = await api('POST', '/api/loans/' + l.id + '/due', { dueDate: date.value }); l.dueDate = r.dueDate; toast(`Fällig am ${fmtDate(r.dueDate)}.`); draw(); onChanged(); } catch (e) { toast(e.message, true); b.disabled = false; }
        } }, 'Übernehmen');
        const renewBtn = h('button', { class: 'btn small primary', type: 'button', title: `Um die Leihfrist verlängern (${plural(l.loanDays, 'Tag', 'Tage')} ab heute bzw. ab der bisherigen Fälligkeit)`, onclick: async (ev) => {
          const b = ev.currentTarget; b.disabled = true;
          try { const r = await api('POST', '/api/loans/' + l.id + '/renew', {}); l.dueDate = r.dueDate; l.renewals = (l.renewals || 0) + 1; toast(`Verlängert bis ${fmtDate(r.dueDate)}.`); draw(); onChanged(); } catch (e) { toast(e.message, true); b.disabled = false; }
        } }, `+ ${l.loanDays} Tage`);
        actCell.append(renewBtn, h('span', { class: 'ul-or' }, 'oder'), date, setBtn);
      };
      draw();
      return h('tr', null,
        h('td', null, h('div', { class: 'media' }, coverImg(l.coverId, l.itemType, 'mini'),
          h('div', null, h('strong', null, l.title), h('span', { class: 'sub' }, joinNice([TYPES[l.itemType] || l.itemType, l.invNo, l.groupName ? 'Gruppe: ' + l.groupName : null]))))),
        h('td', null, l.lentByName || l.lentBy, h('span', { class: 'sub' }, 'am ' + fmtDateTime(l.loanDate))),
        dueCell,
        h('td', null, l.maxRenewals ? `${l.renewals} von ${l.maxRenewals}` : String(l.renewals)),
        actCell);
    });
    fill(box, h('div', { class: 'table-wrap ul-loans' }, h('table', { class: 'data' },
      h('thead', null, h('tr', null, h('th', null, 'Medium'), h('th', null, 'Ausgegeben von'), h('th', null, 'Fällig'), h('th', null, 'Verlängert'), h('th', null, d.canRenew ? 'Verlängern' : ''))),
      h('tbody', null, rows))));
  }

  async function viewUsers(box) {
    const tenant = schoolOf();
    if (!tenant) { needSchool(box, 'Benutzer'); return; }
    const P = tenantPath(tenant);
    const st = { q: '', filter: '', page: 1, seq: 0, open: new Set() };
    const head = h('div');
    const results = h('div');
    const qIn = h('input', { type: 'search', placeholder: 'Name oder Konto suchen …', 'aria-label': 'Suche', autocomplete: 'off', oninput: debounce(() => { st.q = qIn.value; st.page = 1; load(); }, 300) });
    const fSel = select(USER_FILTERS, '', (v) => { st.filter = v; st.page = 1; load(); }, { 'aria-label': 'Filter' });
    box.append(h('h1', null, 'Benutzer'),
      h('p', { class: 'muted' }, 'Die Konten kommen aus dem Active Directory oder sind lokale Konten, die die Schulträger-Administration angelegt hat (Kennzeichen „lokales Konto“). Klicken Sie auf einen Namen, um seine aktuellen Ausleihen zu sehen – mit Ausgabe, Fälligkeit und Restzeit – und Fristen direkt zu verlängern.'),
      head,
      h('div', { class: 'toolbar' }, qIn, fSel, h('div', { class: 'spacer' }, ''), h('button', { class: 'btn', type: 'button', onclick: () => mailImportDialog(P, load) }, 'E-Mail-Import (CSV) …')),
      results);
    const tileBtn = (label, n, filter, kind) => h('button', { class: 'tile tilebtn' + (st.filter === filter ? ' on' : ''), type: 'button', onclick: () => { st.filter = filter; st.page = 1; fSel.value = filter; load(); } },
      h('div', { class: 'lbl' }, label), h('div', { class: 'num' }, String(n)), kind && n ? badge('Hinweis', kind) : null);
    function drawHead(d) {
      clear(head);
      const s = d.summary;
      head.append(h('div', { class: 'tiles small' }, tileBtn('Konten', s.total, ''), tileBtn('Ohne E-Mail', s.noMail, 'nomail', 'warn'), tileBtn('Nicht mehr im AD', s.missing, 'missing', 'warn'), tileBtn('Deaktiviert', s.disabled, 'disabled')));
      if (s.orphaned > 0) head.append(h('div', { class: 'notice warn' }, h('strong', null, `${s.orphaned} ${s.orphaned === 1 ? 'Konto kommt' : 'Konten kommen'} im AD nicht mehr vor, ${s.orphaned === 1 ? 'hat' : 'haben'} aber noch Medien ausgeliehen. `),
        'Diese Konten werden nicht gelöscht. Sobald alles zurückgegeben ist, entfernt der nächste Abgleich sie automatisch. ', can('reports.view') ? h('a', { href: '#/statistik' }, 'Details in der Statistik') : null, ' ',
        h('button', { class: 'btn small', type: 'button', onclick: () => { st.filter = 'withloans'; fSel.value = 'withloans'; st.page = 1; load(); } }, 'Konten mit Ausleihen anzeigen')));
      const waiting = s.missing - s.orphaned;
      if (waiting > 0) head.append(h('div', { class: 'notice' }, d.cleanup.enabled ? `${waiting} ${waiting === 1 ? 'Konto ist' : 'Konten sind'} im AD nicht mehr vorhanden und ohne Ausleihen. Sie werden ${d.cleanup.graceDays} Tage nach dem Verschwinden beim nächsten Abgleich gelöscht.` : `${waiting} Konten sind im AD nicht mehr vorhanden. Die automatische Löschung ist ausgeschaltet (Einstellungen → Active Directory); Sie können die Konten unten einzeln löschen.`));
      if (d.mailMode === 'Off') head.append(h('div', { class: 'notice' }, 'Der E-Mail-Versand ist auf dem Server nicht eingerichtet. Adressen können Sie trotzdem schon pflegen.'));
    }
    async function load() {
      const my = ++st.seq;
      try {
        const d = await api('GET', P('/api/users', { q: st.q, filter: st.filter, page: st.page }));
        if (my !== st.seq) return;
        drawHead(d);
        clear(results);
        if (!d.items.length) { results.append(h('div', { class: 'card' }, emptyBox('Keine Konten gefunden.'))); return; }
        const body = h('tbody');
        for (const u of d.items) {
          const panel = h('div', { class: 'ul-panel' });
          const detail = h('tr', { class: 'ul-detail', hidden: true }, h('td', { colspan: '5' }, panel));
          const loansCell = h('td');
          const drawCount = () => fill(loansCell, u.openLoans ? badge(String(u.openLoans), u.missingSince ? 'bad' : 'warn') : '0');
          drawCount();
          const toggle = h('button', { class: 'ul-toggle', type: 'button', 'aria-expanded': 'false', title: 'Ausleihen anzeigen' },
            h('span', { class: 'ul-chev', 'aria-hidden': 'true' }, '▸'), h('strong', null, u.displayName));
          const setOpen = (on) => {
            toggle.setAttribute('aria-expanded', on ? 'true' : 'false');
            detail.hidden = !on;
            if (on) { st.open.add(u.sam); userLoansPanel(u, P, panel, () => { /* Zähler bleibt: Verlängern ändert die Anzahl nicht */ }); } else st.open.delete(u.sam);
          };
          toggle.addEventListener('click', () => setOpen(toggle.getAttribute('aria-expanded') !== 'true'));
          body.append(h('tr', { class: 'ul-row' + (u.openLoans ? ' has-loans' : '') },
            h('td', null, toggle, h('span', { class: 'sub mono' }, u.sam),
              h('div', { class: 'badges' }, u.isLocal ? badge('lokales Konto') : null, u.isTeacher ? badge('Lehrkraft') : null, !u.enabled ? badge('deaktiviert', 'bad') : null,
                u.missingSince ? badge('nicht mehr im AD seit ' + fmtDate(u.missingSince), 'warn') : null)),
            loansCell,
            h('td', null, u.mailEffective ? [u.mailEffective, u.mailOverride ? h('span', { class: 'sub' }, 'zugeordnet') : null] : h('span', { class: 'muted' }, '–'),
              u.mailOptout ? h('span', { class: 'sub' }, 'keine Benachrichtigungen') : null),
            h('td', null, u.lastLogin ? fmtDateTime(u.lastLogin) : h('span', { class: 'muted' }, 'noch nie')),
            h('td', { class: 'actions' },
              h('button', { class: 'btn small', type: 'button', onclick: () => userDialog(u, P, load) }, 'Bearbeiten'),
              u.deletable ? h('button', { class: 'btn small danger', type: 'button', onclick: async () => {
                if (!(await confirmBox('Konto löschen?', `„${u.displayName}“ (${u.sam}) wird aus S.A.M. gelöscht. Frühere Ausleihen bleiben als „(Konto gelöscht)“ ohne Namen erhalten, Vormerkungen und Reservierungen des Kontos entfallen.`, 'Löschen', true))) return;
                try { await api('DELETE', P('/api/users/' + encodeURIComponent(u.sam)), {}); toast('Konto gelöscht.'); load(); } catch (e) { toast(e.message, true); }
              } }, 'Löschen') : null)), detail);
          if (st.open.has(u.sam)) setOpen(true);
        }
        results.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data users-table' },
          h('thead', null, h('tr', null, h('th', null, 'Name'), h('th', null, 'Ausleihen'), h('th', null, 'E-Mail'), h('th', null, 'Letzte Anmeldung'), h('th', null, ''))),
          body)),
        pager(results, d.total, d.page, d.pageSize, (p) => { st.page = p; load(); }));
      } catch (e) { if (my === st.seq) { clear(results); results.append(errorBox(e)); } }
    }
    await load();
  }

  // ------------------------------------------------------------------ Diagramme (reines SVG, ohne Bibliothek)
  const SVGNS = 'http://www.w3.org/2000/svg';
  const MONTHS = ['Jan', 'Feb', 'Mär', 'Apr', 'Mai', 'Jun', 'Jul', 'Aug', 'Sep', 'Okt', 'Nov', 'Dez'];
  const fmtMonth = (ym) => { const [y, m] = String(ym).split('-'); return `${MONTHS[Number(m) - 1]} ${y.slice(2)}`; };
  const fmtMonthLong = (ym) => { const [y, m] = String(ym).split('-'); return `${MONTHS[Number(m) - 1]} ${y}`; };
  const nf = (n) => Number(n).toLocaleString('de-DE', { maximumFractionDigits: 1 });
  function sv(tag, attrs, ...kids) {
    const el = document.createElementNS(SVGNS, tag);
    for (const [k, v] of Object.entries(attrs || {})) if (v !== undefined && v !== null) el.setAttribute(k, String(v));
    for (const k of kids.flat(Infinity)) if (k !== null && k !== undefined && k !== false) el.append(k instanceof Node ? k : document.createTextNode(String(k)));
    return el;
  }
  // runde Achsenschritte (1, 2, 5 × 10^n); bei Zählwerten nie unter 1
  function niceScale(max, integer) {
    if (!(max > 0)) return { max: integer ? 4 : 1, step: integer ? 1 : 0.25 };
    const raw = max / 4;
    const mag = Math.pow(10, Math.floor(Math.log10(raw)));
    const norm = raw / mag;
    let step = (norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 5 ? 5 : 10) * mag;
    if (integer && step < 1) step = 1;
    return { step, max: Math.ceil(max / step - 1e-9) * step };
  }
  // Wertetabelle als Alternative zum Diagramm (barrierefrei, auch wenn Farben nicht unterscheidbar sind)
  function vizTable(headers, rows) {
    return h('details', { class: 'viz-table' }, h('summary', null, 'Werte als Tabelle anzeigen'),
      h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
        h('thead', null, h('tr', null, headers.map((x) => h('th', null, x)))),
        h('tbody', null, rows.map((r) => h('tr', null, r.map((c) => h('td', null, c))))))));
  }
  // gemeinsame Hülle: Legende (ab zwei Reihen), Diagramm, Tooltip
  function vizFrame(svg, series, tip) {
    const legend = series.length > 1 ? h('div', { class: 'viz-legend' }, series.map((s) => h('span', { class: 'lg' }, h('span', { class: 'key ' + s.cls }), s.name))) : null;
    return h('div', { class: 'viz-chart' }, legend, h('div', { class: 'viz-plot' }, svg, tip));
  }
  function placeTip(tip, svg, W, x, y) {
    const r = svg.getBoundingClientRect();
    const px = (x / W) * r.width;
    tip.hidden = false;
    const w = tip.offsetWidth || 150;
    tip.style.left = Math.max(0, Math.min(r.width - w, px + 14 > r.width - w ? px - w - 14 : px + 14)) + 'px';
    tip.style.top = Math.max(0, y * (r.width / W) - 6) + 'px';
  }
  const tipRow = (cls, value, name) => h('div', { class: 'tip-r' }, h('span', { class: 'key ' + cls }), h('strong', null, value), h('span', { class: 'muted' }, name));

  // Breite der Zeichenfläche: auf schmalen Bildschirmen schrumpft sie mit, damit die Beschriftung lesbar bleibt (nicht nur der Maßstab)
  const chartWidth = () => { const m = document.getElementById('main'); const w = m ? m.clientWidth - 72 : 720; return Math.max(300, Math.min(720, Math.round(w))); };
  const maxTickLabels = (pw) => Math.max(3, Math.min(9, Math.floor(pw / 52)));

  // Liniendiagramm: mehrere Reihen über gleiche X-Positionen, Fadenkreuz + gemeinsamer Tooltip
  function lineChart({ labels, longLabels, series, aria }) {
    const W = chartWidth(), H = 260, M = { l: 44, r: 18, t: 16, b: 30 };
    const pw = W - M.l - M.r, ph = H - M.t - M.b, n = labels.length;
    const sc = niceScale(Math.max(0, ...series.flatMap((s) => s.values)), true);
    const X = (i) => M.l + (n === 1 ? pw / 2 : (pw * i) / (n - 1));
    const Y = (v) => M.t + ph - (v / sc.max) * ph;
    const svg = sv('svg', { class: 'viz-svg', viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': aria, tabindex: '0' });
    const steps = Math.round(sc.max / sc.step);
    for (let k = 0; k <= steps; k++) {
      const v = k * sc.step, y = Y(v);
      svg.append(sv('line', { class: k === 0 ? 'axis' : 'grid', x1: M.l, x2: W - M.r, y1: y, y2: y }), sv('text', { class: 'tick', x: M.l - 8, y: y + 4, 'text-anchor': 'end' }, nf(v)));
    }
    const every = Math.max(1, Math.ceil(n / maxTickLabels(pw)));
    labels.forEach((l, i) => { if (i % every === 0) svg.append(sv('text', { class: 'tick', x: X(i), y: H - 8, 'text-anchor': n === 1 ? 'middle' : (i === 0 ? 'start' : 'middle') }, l)); });
    series.forEach((s) => svg.append(sv('path', { class: 'ln ' + s.cls, d: s.values.map((v, i) => `${i ? 'L' : 'M'}${X(i).toFixed(1)},${Y(v).toFixed(1)}`).join(' ') })));
    // Endpunkte mit Wert (Wert der höheren Reihe oberhalb, der niedrigeren unterhalb des Punktes)
    const ends = series.map((s, si) => ({ s, si, v: s.values[n - 1] })).sort((a, b) => b.v - a.v);
    ends.forEach((e, rank) => {
      svg.append(sv('circle', { class: 'dot ' + e.s.cls, cx: X(n - 1), cy: Y(e.v), r: 4.5 }),
        sv('text', { class: 'endval', x: X(n - 1), y: Y(e.v) + (rank === 0 || ends.length === 1 ? -11 : 19), 'text-anchor': 'end' }, nf(e.v)));
    });
    const cross = sv('line', { class: 'cross', y1: M.t, y2: M.t + ph, x1: 0, x2: 0 });
    const hov = series.map((s) => sv('circle', { class: 'dot hov ' + s.cls, r: 4.5, cx: 0, cy: 0 }));
    svg.append(cross, ...hov);
    const hit = sv('rect', { class: 'hit', x: M.l, y: M.t, width: pw, height: ph });
    svg.append(hit);
    const tip = h('div', { class: 'viz-tip', hidden: true, role: 'status' });
    let cur = -1;
    function show(i) {
      cur = i;
      cross.setAttribute('x1', X(i)); cross.setAttribute('x2', X(i)); cross.classList.add('on');
      hov.forEach((c, si) => { c.setAttribute('cx', X(i)); c.setAttribute('cy', Y(series[si].values[i])); c.classList.add('on'); });
      clear(tip);
      add(tip, [h('div', { class: 'tip-h' }, (longLabels || labels)[i]), series.map((s) => tipRow(s.cls, nf(s.values[i]), s.name))]);
      placeTip(tip, svg, W, X(i), Math.min(...series.map((s) => Y(s.values[i]))));
    }
    function hide() { cur = -1; cross.classList.remove('on'); hov.forEach((c) => c.classList.remove('on')); tip.hidden = true; }
    hit.addEventListener('pointermove', (e) => {
      const r = svg.getBoundingClientRect();
      const x = ((e.clientX - r.left) / r.width) * W;
      show(Math.max(0, Math.min(n - 1, n === 1 ? 0 : Math.round(((x - M.l) / pw) * (n - 1)))));
    });
    hit.addEventListener('pointerleave', hide);
    svg.addEventListener('blur', hide);
    svg.addEventListener('keydown', (e) => {
      if (e.key === 'ArrowRight') { e.preventDefault(); show(Math.min(n - 1, cur + 1)); } else if (e.key === 'ArrowLeft') { e.preventDefault(); show(Math.max(0, cur < 0 ? n - 1 : cur - 1)); } else if (e.key === 'Escape') hide();
    });
    return vizFrame(svg, series, tip);
  }

  // Säulendiagramm einer Reihe: Säulen höchstens 24 px breit, oben 4 px gerundet, unten gerade
  function columnChart({ labels, longLabels, values, name, cls, aria, extra }) {
    const W = chartWidth(), H = 220, M = { l: 44, r: 18, t: 16, b: 30 };
    const pw = W - M.l - M.r, ph = H - M.t - M.b, n = labels.length;
    const sc = niceScale(Math.max(0, ...values), true);
    const Y = (v) => M.t + ph - (v / sc.max) * ph;
    const slot = pw / n, bw = Math.max(2, Math.min(24, slot * 0.62));
    const svg = sv('svg', { class: 'viz-svg', viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': aria });
    const steps = Math.round(sc.max / sc.step);
    for (let k = 0; k <= steps; k++) {
      const v = k * sc.step, y = Y(v);
      svg.append(sv('line', { class: k === 0 ? 'axis' : 'grid', x1: M.l, x2: W - M.r, y1: y, y2: y }), sv('text', { class: 'tick', x: M.l - 8, y: y + 4, 'text-anchor': 'end' }, nf(v)));
    }
    const every = Math.max(1, Math.ceil(n / maxTickLabels(pw)));
    const tip = h('div', { class: 'viz-tip', hidden: true, role: 'status' });
    const bars = [];
    values.forEach((v, i) => {
      const cx = M.l + slot * i + slot / 2, x = cx - bw / 2, y = Y(v), base = M.t + ph, r = Math.min(4, bw / 2, (base - y) / 2);
      if (i % every === 0) svg.append(sv('text', { class: 'tick', x: cx, y: H - 8, 'text-anchor': 'middle' }, labels[i]));
      let bar = null;
      if (v > 0) {
        bar = sv('path', { class: 'bar ' + cls, d: `M${x},${base} V${y + r} Q${x},${y} ${x + r},${y} H${x + bw - r} Q${x + bw},${y} ${x + bw},${y + r} V${base} Z` });
        svg.append(bar);
      }
      bars.push(bar);
    });
    values.forEach((v, i) => {
      const cx = M.l + slot * i + slot / 2;
      const hit = sv('rect', { class: 'hit', x: M.l + slot * i, y: M.t, width: slot, height: ph, tabindex: '-1' });
      const on = () => {
        bars.forEach((b) => b && b.classList.remove('on')); if (bars[i]) bars[i].classList.add('on');
        clear(tip); add(tip, [h('div', { class: 'tip-h' }, (longLabels || labels)[i]), tipRow(cls, nf(v), name), extra ? extra(i) : null]);
        placeTip(tip, svg, W, cx, Y(v));
      };
      hit.addEventListener('pointermove', on);
      hit.addEventListener('pointerleave', () => { bars.forEach((b) => b && b.classList.remove('on')); tip.hidden = true; });
      svg.append(hit);
    });
    return vizFrame(svg, [{ name, cls }], tip);
  }

  // Rangliste als waagerechte Balken (eine Farbe, Wert am Balkenende)
  function rankBars(rows, empty) {
    if (!rows.length) return emptyBox(empty || 'Keine Daten im Zeitraum.');
    const max = Math.max(1, ...rows.map((r) => r.value));
    return h('div', { class: 'rankbars' }, rows.map((r) => {
      const bar = h('div', { class: 'rb-bar' });
      bar.style.width = Math.max(1.5, (r.value / max) * 100) + '%';
      return h('div', { class: 'rb-row', title: r.title || null },
        h('div', { class: 'rb-label' }, h('span', { class: 'rb-name' }, r.label), r.sub ? h('span', { class: 'sub' }, r.sub) : null),
        h('div', { class: 'rb-track' }, bar), h('div', { class: 'rb-val' }, nf(r.value)));
    }));
  }

  // ------------------------------------------------------------------ Statistik
  const pad2 = (n) => String(n).padStart(2, '0');
  const isoYmd = (y, m, d) => `${y}-${pad2(m)}-${pad2(d)}`;
  function monthsBackRange(n) {
    const t = new Date();
    const s = new Date(t.getFullYear(), t.getMonth() - (n - 1), 1);
    return { from: isoYmd(s.getFullYear(), s.getMonth() + 1, 1), to: todayIso() };
  }
  const REPORT_PRESETS = [
    ['m12', 'Letzte 12 Monate', () => monthsBackRange(12)],
    ['m6', 'Letzte 6 Monate', () => monthsBackRange(6)],
    ['m3', 'Letzte 3 Monate', () => monthsBackRange(3)],
    ['m24', 'Letzte 24 Monate', () => monthsBackRange(24)],
    ['y0', 'Dieses Kalenderjahr', () => { const y = new Date().getFullYear(); return { from: isoYmd(y, 1, 1), to: todayIso() }; }],
    ['y1', 'Letztes Kalenderjahr', () => { const y = new Date().getFullYear() - 1; return { from: isoYmd(y, 1, 1), to: isoYmd(y, 12, 31) }; }],
    ['custom', 'Eigener Zeitraum …', null],
  ];

  async function viewReports(box) {
    const st = { preset: 'm12', from: '', to: '', seq: 0 };
    const body = h('div', { class: 'reportbody' });
    const info = h('p', { class: 'muted' });
    const fromIn = h('input', { type: 'date', 'aria-label': 'Von', max: todayIso() });
    const toIn = h('input', { type: 'date', 'aria-label': 'Bis', max: todayIso() });
    const customRow = h('span', { class: 'customrange', hidden: true }, fromIn, ' bis ', toIn, ' ', h('button', { class: 'btn small', type: 'button', onclick: () => { st.from = fromIn.value; st.to = toIn.value; if (!st.from || !st.to) { toast('Bitte Anfang und Ende angeben.', true); return; } load(); } }, 'Anwenden'));
    const exportBox = h('span', { class: 'exports' });
    const presetSel = select(REPORT_PRESETS.map(([v, l]) => [v, l]), st.preset, (v) => {
      st.preset = v; customRow.hidden = v !== 'custom';
      if (v !== 'custom') { const r = REPORT_PRESETS.find((p) => p[0] === v)[2](); st.from = r.from; st.to = r.to; load(); }
    }, { 'aria-label': 'Zeitraum' });
    { const r = REPORT_PRESETS[0][2](); st.from = r.from; st.to = r.to; fromIn.value = r.from; toIn.value = r.to; }
    box.append(h('h1', null, 'Statistik'), info,
      h('div', { class: 'toolbar' }, h('label', { class: 'inlinelabel' }, 'Zeitraum ', presetSel), customRow, h('div', { class: 'spacer' }), exportBox), body);

    const exportHref = (kind) => '/api/reports/export?' + qs({ kind, from: st.from, to: st.to });
    const tile = (label, value, sub, cls) => h('div', { class: 'tile' }, h('div', { class: 'lbl' }, label), h('div', { class: 'num' }, String(value)), sub ? h('div', { class: 'sub ' + (cls || '') }, sub) : null);
    const card = (title, hint, content) => h('section', { class: 'card viz-card' }, h('h2', null, title), hint ? h('p', { class: 'muted' }, hint) : null, content);
    const noteBlock = (n) => {
      const c = h('div', { class: 'notice ' + (n.level === 'warn' ? 'warn' : '') }, h('strong', null, n.title), h('p', null, n.text));
      if (n.hidden) c.append(h('p', { class: 'muted' }, 'Die Namen sehen Personen mit dem Recht „Ausleihe und Rückgabe“.'));
      else if (n.rows && n.rows.length) {
        c.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Konto'), isAdmin() ? h('th', null, 'Schule') : null, h('th', null, 'Nicht mehr im AD seit'), h('th', null, 'Noch ausgeliehen'))),
          h('tbody', null, n.rows.map((r) => h('tr', null, h('td', null, h('strong', null, r.name), h('span', { class: 'sub mono' }, r.sam)), isAdmin() ? h('td', null, r.school) : null, h('td', null, r.since), h('td', null, badge(String(r.loans), 'bad'), h('span', { class: 'sub' }, r.media))))))));
        if (n.count > n.rows.length) c.append(h('p', { class: 'muted' }, `… und ${n.count - n.rows.length} weitere.`));
      }
      if (n.kind === 'orphaned' && isLibAdmin()) c.append(h('p', null, h('a', { href: '#/benutzer' }, 'Zur Benutzerverwaltung')));
      return c;
    };

    function render(d) {
      clear(body);
      const k = d.kpis;
      info.textContent = `${d.scope.all ? 'Alle Schulen' : d.scope.name} · ${fmtDate(d.period.from)} bis ${fmtDate(d.period.to)}`;
      clear(exportBox);
      add(exportBox, [h('span', { class: 'muted' }, 'Export (CSV): '), h('a', { class: 'btn small', href: exportHref('timeline') }, 'Verlauf'), h('a', { class: 'btn small', href: exportHref('by-type') }, 'Grundarten'), h('a', { class: 'btn small', href: exportHref('top-items') }, 'Meistausgeliehen'),
        d.canSeeNames ? [h('a', { class: 'btn small', href: exportHref('loans') }, 'Ausleihen'), h('a', { class: 'btn small', href: exportHref('overdue') }, 'Überfällige')] : null]);
      // Hinweise zuerst: sie verlangen Handlung
      d.notices.forEach((n) => body.append(noteBlock(n)));
      const stock = k.itemsTotal - k.itemsRetired;
      body.append(h('div', { class: 'tiles' },
        tile('Medien im Bestand', nf(stock), [k.itemsDefect ? `${k.itemsDefect} defekt` : '', k.itemsLost ? `${k.itemsLost} verloren` : ''].filter(Boolean).join(' · ') || null),
        tile('Zurzeit ausgeliehen', nf(k.openLoans), k.overdueLoans ? `${k.overdueLoans} überfällig` : 'nichts überfällig', k.overdueLoans ? 'bad' : ''),
        tile('Ausleihen im Zeitraum', nf(k.loansInPeriod), `${nf(k.returnsInPeriod)} Rückgaben`),
        tile('Ø Leihdauer', k.avgLoanDays === null || k.avgLoanDays === undefined ? '–' : `${nf(k.avgLoanDays)} Tage`, k.returnsInPeriod ? `${nf(k.lateReturns)} von ${nf(k.returnsInPeriod)} verspätet zurück` : 'noch keine Rückgaben'),
        tile('Entleiher im Zeitraum', nf(k.activeBorrowers), k.renewals ? `${nf(k.renewals)} Verlängerungen` : null),
        tile('Offene Vormerkungen', nf(k.openReservations)),
        tile('Kalender-Reservierungen', nf(k.bookings), `${nf(k.bookingItemHours)} Gerätestunden${k.bookingsCancelled ? ` · ${k.bookingsCancelled} storniert` : ''}`)));

      const tl = d.timeline;
      const labels = tl.map((m) => fmtMonth(m.month)), longs = tl.map((m) => fmtMonthLong(m.month));
      body.append(card('Ausleihen und Rückgaben je Monat', null, h('div', null,
        lineChart({ labels, longLabels: longs, aria: `Ausleihen und Rückgaben je Monat, ${fmtDate(d.period.from)} bis ${fmtDate(d.period.to)}`, series: [{ name: 'Ausleihen', cls: 's1', values: tl.map((m) => m.loans) }, { name: 'Rückgaben', cls: 's2', values: tl.map((m) => m.returns) }] }),
        vizTable(['Monat', 'Ausleihen', 'Rückgaben'], tl.map((m) => [fmtMonthLong(m.month), nf(m.loans), nf(m.returns)])))));

      if (tl.some((m) => m.bookings > 0)) {
        body.append(card('Kalender-Reservierungen je Monat', `Aufbewahrung der Buchungen: ${d.retention.bookingDays} Tage – ältere Monate zeigen deshalb keine Werte.`, h('div', null,
          columnChart({ labels, longLabels: longs, values: tl.map((m) => m.bookings), name: 'Reservierungen', cls: 's1', aria: 'Kalender-Reservierungen je Monat', extra: (i) => h('div', { class: 'tip-r' }, h('span', { class: 'muted' }, `${nf(tl[i].bookingHours)} Gerätestunden`)) }),
          vizTable(['Monat', 'Reservierungen', 'Gerätestunden'], tl.map((m) => [fmtMonthLong(m.month), nf(m.bookings), nf(m.bookingHours)])))));
      }

      const grid = h('div', { class: 'reportgrid' });
      grid.append(
        card('Ausleihen nach Grundart', 'Im Zeitraum', rankBars(d.byType.filter((t) => t.loans > 0 || t.open > 0).map((t) => ({ label: t.label, value: t.loans, sub: `${nf(t.items)} Medien · ${nf(t.open)} ausgeliehen${t.overdue ? ` · ${t.overdue} überfällig` : ''}` })), 'Keine Ausleihen im Zeitraum.')),
        card('Meistausgeliehene Medien', 'Top 10 im Zeitraum', rankBars(d.topItems.map((t) => ({ label: t.title, value: t.loans, sub: `${t.invNo} · ${t.typeLabel}`, title: t.title })), 'Keine Ausleihen im Zeitraum.')),
        card('Beliebte Kategorien', 'Top 10 im Zeitraum', rankBars(d.topCategories.map((t) => ({ label: t.category, value: t.loans })), 'Keine Ausleihen im Zeitraum.')));
      if (d.topBooked.length) grid.append(card('Meistgebuchte Geräte', 'Gebuchte Stunden im Zeitraum', rankBars(d.topBooked.map((t) => ({ label: t.title, value: t.hours, sub: `${t.invNo} · ${nf(t.bookings)} Reservierungen`, title: t.title })))));
      body.append(grid);

      if (d.bySchool) {
        body.append(card('Vergleich der Schulen', 'Bestand und Ausleihen im Zeitraum', h('div', { class: 'table-wrap' }, h('table', { class: 'data' },
          h('thead', null, h('tr', null, h('th', null, 'Schule'), h('th', null, 'Medien'), h('th', null, 'Ausleihen'), h('th', null, 'Zurzeit ausgeliehen'), h('th', null, 'Überfällig'), h('th', null, 'Reservierungen'))),
          h('tbody', null, d.bySchool.map((s) => h('tr', null, h('td', null, h('strong', null, s.shortName), h('span', { class: 'sub' }, s.name)), h('td', null, nf(s.items)), h('td', null, nf(s.loans)), h('td', null, nf(s.openLoans)), h('td', null, s.overdue ? badge(String(s.overdue), 'bad') : '0'), h('td', null, nf(s.bookings)))))))));
      }
      body.append(h('p', { class: 'muted' }, `Zurückgegebene Ausleihen bleiben für die Statistik erhalten; nach ${d.retention.anonymizeLoansDays} Tagen wird der Name der Person entfernt, die Zahlen bleiben.`));
    }

    async function load() {
      const my = ++st.seq;
      body.classList.add('busy');
      try {
        const d = await api('GET', '/api/reports/overview?' + qs({ from: st.from, to: st.to }));
        if (my !== st.seq) return;
        render(d);
      } catch (e) { if (my === st.seq) { clear(body); body.append(errorBox(e)); } } finally { if (my === st.seq) body.classList.remove('busy'); }
    }
    await load();
  }

  // ------------------------------------------------------------------ Start
  async function boot() {
    try { Object.assign(BRAND, await api('GET', '/api/branding')); } catch { /* Standardwerte */ }
    applyBrand();
    try { state.me = await api('GET', '/api/me'); startApp(); return; } catch { /* nicht angemeldet */ }
    const g = await guestInfo();
    if (g) startGuest(g); else showLogin('', true);
  }
  boot();
})();
