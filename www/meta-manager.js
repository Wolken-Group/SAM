/* S.A.M. – Metadaten-Manager (Oberfläche)
 *
 * Reiter: „Titel bearbeiten“ (Katalogsätze von Hand ändern, unterstützt durch die Katalogquellen und die Bildersuche), „Abgleich“, „Titelbilder“ und
 * „Zwischenspeicher“ (nur Schulträger). Die Datei wird vor app.js geladen und meldet sich unter SamModules.metaManager an; app.js ruft
 * die Fabrik beim ersten Aufruf der Seite mit seinen Bausteinen (Toolkit) auf. Kein Build-Schritt, keine Inline-Styles (CSP).
 */
(function () {
  'use strict';
  window.SamModules = window.SamModules || {};
  window.SamModules.metaManager = function create(T) {
    const { h, clear, api, qs, toast, field, select, badge, typeBadge, emptyBox, errorBox, coverImg, joinNice, debounce, pager, confirmBox,
      fmtDate, fmtDateTime, fmtBytes, plural, isAdmin, refreshChangeBadge, prepareImage, storeRemoteImage, normalizeAllImages, imgAuto } = T;

    // ---- gemeinsame Bausteine der Reiter
    const statTile = (n, label) => h('div', { class: 'stat' }, h('span', { class: 'num' }, String(n)), h('span', { class: 'lbl' }, label));
    const identLine = (r) => [r.isbn ? 'ISBN ' + r.isbn : null, r.ean ? 'EAN ' + r.ean : null, r.issn ? 'ISSN ' + r.issn : null].filter(Boolean).join(' · ');
    const copiesLine = (r) => `${plural(r.copies, 'Exemplar', 'Exemplare')} an ${plural(r.schools, 'Schule', 'Schulen')}`;
    // Filterleiste einer Liste: Anzeige, Grundart (ab zwei Grundarten) und Suche; st = { view, kind, q, page }, onChange lädt die Liste neu
    function drawFilterBar(bar, st, views, kinds, onChange) {
      clear(bar);
      const change = (patch) => { Object.assign(st, patch, { page: 1 }); onChange(); };
      const qIn = h('input', { type: 'search', class: 'grow', placeholder: 'Titel, Autor, ISBN …', 'aria-label': 'Suche', autocomplete: 'off', value: st.q, oninput: debounce(() => change({ q: qIn.value.trim() }), 300) });
      if (views) bar.append(select(views, st.view, (v) => change({ view: v }), { 'aria-label': 'Anzeige' }));
      if (kinds.length > 1) bar.append(select([['', 'Alle Grundarten'], ...kinds.map((k) => [k.key, k.label])], st.kind, (v) => change({ kind: v }), { 'aria-label': 'Grundart' }));
      bar.append(qIn);
    }
    // Knopf sperren, solange die Aktion läuft; bei einem Fehler Meldung zeigen und wieder freigeben
    const busy = async (btn, fn) => {
      btn.disabled = true;
      try { await fn(); } catch (e) { toast(e.message, true); btn.disabled = false; }
    };

    // Karte „Bildgröße“ (Schulträger): alle Titelbilder auf die Standardgröße bringen. reload: Anzeige neu laden
    function imageSizeCard(im, reload) {
      const todo = Math.max(0, Number(im.total || 0) - Number(im.normalized || 0));
      const prog = h('p', { class: 'hint', 'aria-live': 'polite' });
      const btn = h('button', { class: 'btn', type: 'button', disabled: todo === 0 || imgAuto.running }, todo ? `Bilder vereinheitlichen (${todo})` : 'Alle Bilder haben die Standardgröße');
      btn.addEventListener('click', async () => {
        btn.disabled = true;
        try {
          const res = await normalizeAllImages((done, failed, total) => { prog.textContent = `${done} von ${total} Bildern umgerechnet${failed ? `, ${failed} nicht möglich` : ''} …`; });
          toast(`${res.done} Bilder umgerechnet${res.failed ? `, ${res.failed} konnten nicht umgerechnet werden` : ''}.`, res.failed > 0);
        } catch (e) { toast(e.message, true); }
        reload();
      });
      return h('div', { class: 'card' },
        h('h2', null, 'Titelbilder'),
        h('p', null, `Standardgröße: ${im.width} × ${im.height} Pixel (JPEG). ${im.normalized || 0} von ${im.total || 0} Bildern haben diese Größe; Speicherbedarf aller Bilder: ${fmtBytes(im.bytes)}.`),
        h('p', { class: 'hint' }, 'Neue Bilder werden beim Hochladen automatisch umgerechnet. Bilder, die der Cover-Dienst im Hintergrund geladen hat, und ältere Bilder rechnet S.A.M. selbsttätig um, sobald sich ein Schulträger-Administrator anmeldet (abschaltbar unter Einstellungen → Ausleihe und Bestand). Die Seite muss dafür geöffnet bleiben; der Knopf ist für einen erneuten Versuch.'),
        h('div', { class: 'toolbar' }, btn), prog);
    }

    async function metaCachePanel(box) {
      const out = h('div');
      box.append(h('h2', null, 'Zwischenspeicher der Katalogdaten'),
        h('p', { class: 'muted' }, 'Jeder Titel wird nur einmal gespeichert (Katalogsatz); die Exemplare aller Schulen verweisen darauf. Sätze ohne Exemplar sind reiner Zwischenspeicher für abgerufene Daten und werden nach Ablauf der Frist automatisch entfernt. Sätze mit Exemplaren bleiben immer erhalten.'), out);
      async function clearCache(kind, text) {
        if (!(await confirmBox('Zwischenspeicher leeren', text, 'Löschen', true))) return;
        try { const r = await api('DELETE', '/api/admin/meta-cache?' + qs({ kind }), {}); toast(`${r.deleted} Einträge gelöscht.`); load(); } catch (e) { toast(e.message, true); }
      }
      async function load() {
        try {
          const d = await api('GET', '/api/admin/meta-cache');
          clear(out);
          if (!d.enabled) out.append(h('div', { class: 'card' }, emptyBox('Der Zwischenspeicher ist ausgeschaltet (Library.Metadata.Cache.Enabled). Katalogsätze der Exemplare bleiben davon unberührt.')));
          const r = d.records || {};
          out.append(h('div', { class: 'card' },
            h('div', { class: 'stats' },
              h('div', { class: 'stat' }, h('span', { class: 'num' }, String(r.sharedUsed || 0)), h('span', { class: 'lbl' }, 'gemeinsame Katalogsätze mit Exemplaren')),
              h('div', { class: 'stat' }, h('span', { class: 'num' }, String(r.private || 0)), h('span', { class: 'lbl' }, 'schuleigene Katalogsätze')),
              h('div', { class: 'stat' }, h('span', { class: 'num' }, String(r.cacheOnly || 0)), h('span', { class: 'lbl' }, 'nur Zwischenspeicher')),
              h('div', { class: 'stat' }, h('span', { class: 'num' }, String(r.expired || 0)), h('span', { class: 'lbl' }, `davon älter als ${d.ttlDays} Tage`)),
              h('div', { class: 'stat' }, h('span', { class: 'num' }, String(r.hits || 0)), h('span', { class: 'lbl' }, 'Treffer aus dem Speicher')),
              h('a', { class: 'stat', href: '#/aenderungen' }, h('span', { class: 'num' }, String(d.pendingChanges || 0)), h('span', { class: 'lbl' }, 'offene Änderungsvorschläge'))),
            r.oldest ? h('p', { class: 'hint' }, `Ältester Zwischenspeicher-Eintrag: ${fmtDate(r.oldest)}. Höchstens ${d.maxEntries} Einträge ohne Exemplar.`) : null,
            h('div', { class: 'toolbar' },
              h('button', { class: 'btn', type: 'button', disabled: !(r.expired > 0), onclick: () => clearCache('expired', 'Abgelaufene Zwischenspeicher-Einträge löschen? Katalogsätze mit Exemplaren sind nicht betroffen.') }, 'Abgelaufene entfernen'),
              h('button', { class: 'btn', type: 'button', disabled: !(r.cacheOnly > 0), onclick: () => clearCache('unused', 'Alle Katalogsätze ohne Exemplar löschen? Sie werden bei Bedarf neu abgerufen.') }, 'Alle ohne Exemplar entfernen'))));
          out.append(imageSizeCard(d.images || {}, load));
          if ((d.schools || []).length) {
            out.append(h('div', { class: 'table-wrap' }, h('table', { class: 'data compact' },
              h('thead', null, h('tr', null, h('th', null, 'Schule'), h('th', null, 'Exemplare'), h('th', null, 'Schuleigene Katalogsätze'))),
              h('tbody', null, d.schools.map((m) => h('tr', null, h('td', null, m.tenantName), h('td', null, String(m.items)), h('td', null, String(m.privateRecords))))))));
          }
        } catch (e) { clear(out); out.append(errorBox(e)); }
      }
      await load();
    }

    // ------------------------------------------------------------------ Metadaten-Manager (Version 15)
    // Reiter „Abgleich“ (Bibliotheksadmins und Schulträger): Die Katalogdaten werden regelmäßig mit Open Library und Google Books verglichen.
    // Über jeden Unterschied entscheidet eine Person im Einzelfall. Bibliotheksadmins reichen ihn als Vorschlag ein; übernommen wird er erst,
    // wenn alle Schulen, die den Titel besitzen, bestätigt haben (Seite „Änderungsvorschläge“). Die Schulträger-Administration übernimmt
    // Änderungen sofort, ohne Zustimmung der Schulen.
    // Reiter „Zwischenspeicher“ (nur Schulträger): der frühere Menüpunkt „Katalog-Zwischenspeicher“.
    const SYNC_VIEWS = [['open', 'Mit Unterschieden'], ['proposed', 'Vorschlag wartet auf Bestätigung'], ['dismissed', 'Verworfen'], ['nosummary', 'Ohne Zusammenfassung'], ['all', 'Alle prüfbaren Titel']];
    const SYNC_EMPTY = {
      open: 'Keine offenen Unterschiede. Neue Ergebnisse erscheinen nach dem nächsten Lauf oder über „Jetzt abgleichen“.',
      proposed: 'Zu keinem Titel wartet ein Vorschlag aus dem Abgleich auf Bestätigung.',
      dismissed: 'Es wurden keine Ergebnisse verworfen.',
      nosummary: 'Alle prüfbaren Titel haben eine Zusammenfassung.',
      all: 'Es gibt keine prüfbaren Titel. Schalten Sie den Abgleich bei der Grundart ein (Seite „Grundarten“); geprüft werden Titel mit ISBN, EAN oder ISSN.',
    };
    const fmtSyncValue = (v) => (Array.isArray(v) ? v.join('; ') : v === null || v === undefined ? '' : String(v));

    // ------------------------------------------------------------------ Metadaten-Manager: Reiter „Titelbilder“ (Version 15.1)
    // Cover- und Bildersuche für die gemeinsamen Katalogsätze (Buch, Zeitschrift, CD). Die Vorschläge liefert dieselbe Suche wie die Medienmaske
    // (Open Library, Google Books, Amazon u. a.; ohne Zugangsschlüssel). Ein Titel ohne Bild bekommt das gewählte Bild sofort; ein vorhandenes Titelbild
    // zu ersetzen ist für Bibliotheksadmins ein Vorschlag, den alle Schulen mit Exemplaren des Titels bestätigen müssen (Seite „Änderungsvorschläge“);
    // die Schulträger-Administration ersetzt es sofort, ohne Zustimmung der Schulen.
    const COVER_VIEWS = [['missing', 'Ohne Titelbild'], ['all', 'Alle Titel (Bild ersetzen)'], ['proposed', 'Bildvorschlag wartet auf Bestätigung']];
    const COVER_EMPTY = {
      missing: 'Alle Titel haben ein Titelbild.',
      all: 'Es gibt keine gemeinsamen Katalogsätze mit Exemplaren.',
      proposed: 'Zu keinem Titel wartet ein Bildvorschlag auf Bestätigung.',
    };

    // Bildersuche zu einem Katalogsatz: Vorschläge der Katalogquellen ansehen oder ein eigenes Bild hochladen. onChosen(imageId, info) setzt
    // das Bild; info = { via: 'search' | 'upload', label } nennt die Herkunft. Für die Bearbeitungsmaske: opts.current() liefert Titel und
    // Autor aus dem Formular (statt aus dem gespeicherten Satz), opts.note ersetzt den Hinweis über den Vorschlägen (null = keiner),
    // opts.closeOnPick schließt die Auswahl nach dem Übernehmen (die Seite wird dort nicht neu geladen).
    function coverPicker(rec, onChosen, opts = {}) {
      const query = h('input', { type: 'search', maxlength: '200', autocomplete: 'off', 'aria-label': `Suchbegriff für die Bildersuche zu ${rec.title}` });
      const status = h('div', { class: 'sug-status', 'aria-live': 'polite' });
      const grid = h('div', { class: 'sug-grid' });
      const fileIn = h('input', { type: 'file', accept: 'image/jpeg,image/png,image/webp,image/gif', hidden: true });
      const panel = h('div', { class: 'sugbox', hidden: true });
      let seq = 0;
      const lock = (on) => grid.querySelectorAll('button').forEach((b) => { b.disabled = on; });
      async function choose(getImageId, info) {
        lock(true);
        try {
          const imageId = await getImageId();
          seq++;
          if (opts.closeOnPick) { panel.hidden = true; lock(false); }
          await onChosen(imageId, info);
        } catch (e) { toast(e.message, true); lock(false); }
      }
      fileIn.addEventListener('change', () => {
        const file = fileIn.files[0]; fileIn.value = '';
        if (!file) return;
        choose(async () => (await api('POST', '/api/images', { data: await prepareImage(file), source: 'upload' })).imageId, { via: 'upload', label: '' });
      });
      async function search(useQuery) {
        const my = ++seq;
        panel.hidden = false;
        clear(grid); clear(status);
        status.append(h('span', { class: 'muted' }, 'Bilder werden gesucht …'));
        const cur = opts.current ? opts.current() : rec;
        const body = { itemType: rec.itemType, isbn: rec.itemType === 'book' ? (rec.isbn || '') : '', ean: rec.ean || '', title: cur.title || '', creator: cur.creator || '' };
        if (useQuery && query.value.trim()) body.query = query.value.trim();
        try {
          const r = await api('POST', '/api/meta/image-candidates', body);
          if (my !== seq) return;
          query.value = r.query || '';
          clear(status);
          const chips = h('div', { class: 'sug-providers' });
          r.providers.forEach((pv) => {
            if (pv.state === 'notconfigured') return;
            chips.append(pv.state === 'ok' ? badge(`${pv.label}: ${pv.count}`, pv.count ? 'ok' : '') : h('span', { class: 'badge bad', title: pv.message || '' }, `${pv.label}: Fehler`));
          });
          status.append(chips);
          const failed = r.providers.filter((pv) => pv.state === 'error');
          if (failed.length) status.append(h('p', { class: 'hint' }, failed.map((pv) => `${pv.label}: ${pv.message || 'nicht erreichbar'}`).join(' · ')));
          if (!r.candidates.length) { status.append(h('p', { class: 'muted' }, 'Keine Bilder gefunden. Ändern Sie den Suchbegriff oder laden Sie ein Bild hoch.')); return; }
          r.candidates.forEach((c) => {
            const img = h('img', { src: `/api/meta/image-candidates/${encodeURIComponent(c.token)}/thumb`, alt: '', decoding: 'async' });
            img.addEventListener('error', () => img.replaceWith(h('span', { class: 'sug-nothumb' }, 'keine Vorschau')), { once: true });
            const size = c.width && c.height ? `${c.width} × ${c.height}` : '';
            const src = /^https?:\/\//.test(c.pageUrl || '') ? h('a', { href: c.pageUrl, target: '_blank', rel: 'noopener noreferrer' }, 'Quelle') : null;
            const btn = h('button', { class: 'sug-pick', type: 'button', 'aria-label': `Dieses Bild übernehmen (${c.providerLabel}${c.host ? ', ' + c.host : ''})`, onclick: () => choose(async () => {
              const pick = await api('POST', '/api/meta/image-pick', { token: c.token });
              const up = await storeRemoteImage(pick);
              if (pick.usedThumbnail) toast('Das Bild liegt nur in Vorschaugröße vor – das Original war nicht abrufbar.');
              return up.imageId;
            }, { via: 'search', label: c.providerLabel || '' }) }, img);
            grid.append(h('div', { class: 'sug-item' }, btn, h('div', { class: 'sug-cap' }, h('span', null, joinNice([c.providerLabel, size])), src)));
          });
        } catch (e) { if (my === seq) { clear(status); status.append(h('p', { class: 'form-error' }, e.message)); } }
      }
      query.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); search(true); } });
      panel.append(h('div', { class: 'sug-head' }, h('strong', null, 'Bildvorschläge'),
        h('button', { class: 'btn small ghost', type: 'button', onclick: () => { seq++; panel.hidden = true; } }, 'Schließen')));
      const note = opts.note !== undefined ? opts.note
        : !rec.coverId ? null
        : isAdmin() ? 'Dieser Titel hat bereits ein Titelbild. Als Schulträger-Administration ersetzen Sie es sofort, ohne Zustimmung der Schulen.'
        : 'Dieser Titel hat bereits ein Titelbild. Ein neues Bild wird erst übernommen, wenn alle Schulen mit Exemplaren dieses Titels bestätigt haben.';
      if (note) panel.append(h('p', { class: 'hint' }, note));
      panel.append(
        h('div', { class: 'metarow' }, query, h('button', { class: 'btn small', type: 'button', onclick: () => search(true) }, 'Neu suchen')),
        status, grid,
        h('p', { class: 'hint' }, 'Die Bilder stammen von Open Library, Google Books und Amazon (bei CDs von MusicBrainz) und können urheberrechtlich geschützt sein. Bitte übernehmen Sie nur Bilder, die Sie verwenden dürfen. Über „Quelle“ sehen Sie, woher ein Bild kommt.'));
      return { el: panel, fileIn, search: () => search(false), upload: () => fileIn.click() };
    }

    async function metaCoverPanel(box) {
      const st = { view: 'missing', kind: '', q: '', page: 1 };
      const head = h('div');
      const filterBox = h('div', { class: 'toolbar' });
      const listBox = h('div');
      let status = null;
      let job = null;
      let images = null;
      let timer = null;
      let wasRunning = false;
      let filtersDrawn = false;

      async function loadImages() {
        if (!isAdmin()) return;
        try { images = (await api('GET', '/api/admin/meta-cache')).images || null; } catch { images = null; }
        if (status) drawHead();
      }
      async function loadStatus() {
        clearTimeout(timer);
        const [d, j] = await Promise.all([api('GET', '/api/meta/covers/status'), api('GET', '/api/covers/job').catch(() => null)]);
        status = d; job = j;
        drawHead();
        if (!filtersDrawn) { filtersDrawn = true; drawFilters(); } // nicht bei jeder Abfrage neu zeichnen (das Suchfeld würde den Fokus verlieren)
        const running = !!(j && j.running);
        if (wasRunning && !running) { loadList(); loadImages(); }
        wasRunning = running;
        if (running) timer = setTimeout(() => { if (head.isConnected) loadStatus().catch(() => { /* Anzeige nur eine Hilfe */ }); }, 2000);
      }
      async function refresh() { await Promise.all([loadStatus(), loadList()]); }

      function drawHead() {
        const c = status.counts;
        const j = job || {};
        const runBtn = h('button', { class: 'btn', type: 'button', disabled: !!j.running || !status.coversEnabled || c.jobable === 0,
          title: 'Sucht für Bücher und CDs ohne Titelbild anhand von ISBN oder EAN automatisch ein Cover.', onclick: async () => {
            try { await api('POST', '/api/covers/job', {}); toast('Die Cover-Suche läuft im Hintergrund. Das kann einige Minuten dauern.'); await loadStatus(); } catch (e) { toast(e.message, true); }
          } }, 'Fehlende Cover automatisch laden');
        // Schulträger: vorhandene, automatisch abgerufene Titelbilder erneut abrufen (die früheren Abrufe waren oft nur 128 bis 180 Pixel breit)
        const refreshBtn = isAdmin() ? h('button', { class: 'btn', type: 'button', disabled: !!j.running || !status.coversEnabled || c.withCover === 0,
          title: 'Ruft die Titelbilder, die ein Cover-Dienst geliefert hat, noch einmal ab und ersetzt sie durch größere Bilder.', onclick: async () => {
            if (!(await confirmBox('Vorhandene Cover neu abrufen', 'Für Titel mit ISBN oder EAN, deren Titelbild von einem Cover-Dienst stammt, wird das Bild erneut abgerufen und durch das neue ersetzt, wenn es größer ist. Das gilt sofort für alle Schulen. Von Hand hochgeladene oder über die Bildersuche gewählte Bilder und Titel mit offenen Änderungsvorschlägen bleiben unberührt. Pro Lauf werden höchstens so viele Titel bearbeitet, wie in den Einstellungen für den Cover-Lauf stehen; der Lauf kann wiederholt werden.', 'Neu abrufen'))) return;
            try { await api('POST', '/api/covers/job', { refresh: true }); toast('Die Titelbilder werden im Hintergrund neu abgerufen. Das kann einige Minuten dauern.'); await loadStatus(); } catch (e) { toast(e.message, true); }
          } }, 'Vorhandene Cover neu abrufen') : null;
        let jobLine = null;
        if (j.running) jobLine = h('p', { 'aria-live': 'polite' }, `Cover-Suche läuft: ${j.done || 0} von ${j.total || 0} Titeln geprüft, ${j.found || 0} Cover ${/erneuert/.test(j.message || '') ? 'ersetzt' : 'gefunden'} …`);
        else if (j.ended) jobLine = h('p', { class: j.ok === false ? 'form-error' : 'hint', 'aria-live': 'polite' }, `Letzter Lauf am ${fmtDateTime(j.ended)}: ${j.message}`);
        clear(head);
        head.append(h('div', { class: 'card' },
          !status.imagesEnabled && !status.coversEnabled ? h('p', { class: 'form-error' }, 'Die Bilder- und Cover-Suche ist ausgeschaltet (Library.Metadata.Images.Enabled bzw. Library.Metadata.Covers.Enabled in der Konfiguration). Bilder lassen sich weiterhin hochladen.') : null,
          h('div', { class: 'stats' },
            statTile(c.eligible, 'Titel mit Exemplaren'), statTile(c.missing, 'ohne Titelbild'), statTile(c.withCover, 'mit Titelbild'), statTile(c.proposed, 'Bildvorschläge warten auf Bestätigung')),
          h('p', { class: 'hint' }, 'Gezeigt werden die gemeinsamen Katalogsätze (Bücher, Zeitschriften, CDs) mit Exemplaren Ihrer Schule (Schulträger: der gewählten Schule bzw. aller Schulen). Ein Bild für einen Titel ohne Titelbild gilt sofort für alle Schulen. Ein vorhandenes Titelbild zu ersetzen ist für Bibliotheksadmins ein Vorschlag, den alle Schulen mit Exemplaren dieses Titels bestätigen müssen; die Schulträger-Administration ersetzt es sofort, ohne Zustimmung der Schulen.'),
          status.coversEnabled
            ? h('p', { class: 'hint' }, `Die automatische Cover-Suche trägt gefundene Bilder nur bei Titeln ohne Titelbild ein (hier: ${c.jobable} Titel mit ISBN oder EAN). Jeder Titel wird frühestens nach 30 Tagen erneut abgefragt.`)
            : null,
          jobLine,
          h('div', { class: 'toolbar' }, status.coversEnabled ? runBtn : null, status.coversEnabled ? refreshBtn : null,
            h('a', { class: 'btn', href: '#/aenderungen' }, 'Änderungsvorschläge ansehen'))));
        if (images) head.append(imageSizeCard(images, loadImages));
      }

      const drawFilters = () => drawFilterBar(filterBox, st, COVER_VIEWS, status ? status.kinds : [], loadList);

      async function setCover(rec, imageId) {
        const res = await api('POST', '/api/meta/covers/set', { recordId: rec.recordId, imageId });
        if (res.mode === 'set') toast('Titelbild gespeichert. Alle Schulen mit diesem Titel sehen es sofort.');
        else if (res.direct) toast('Das Titelbild wurde ersetzt. Als Schulträger-Administration brauchen Sie dafür keine Zustimmung der Schulen.');
        else if (res.applied) toast('Das Titelbild wurde ersetzt: Es ist keine andere Schule betroffen.');
        else toast('Vorschlag eingereicht. Das neue Bild wird übernommen, sobald alle beteiligten Schulen bestätigt haben.');
        refreshChangeBadge();
        await refresh();
      }

      function recordCard(r) {
        const picker = coverPicker(r, (imageId) => setCover(r, imageId));
        const idLine = identLine(r);
        const waiting = r.proposalId !== null && r.proposalId !== undefined;
        const acts = h('div', { class: 'toolbar' });
        if (waiting && r.coverId) {
          acts.append(h('a', { class: 'btn small', href: '#/aenderungen' }, 'Zu den Änderungsvorschlägen'));
        } else {
          if (status.imagesEnabled) acts.append(h('button', { class: 'btn small primary', type: 'button', onclick: () => picker.search() }, r.coverId ? 'Anderes Bild suchen …' : 'Bild suchen …'));
          acts.append(h('button', { class: 'btn small', type: 'button', onclick: () => picker.upload() }, 'Bild hochladen …'));
          if (waiting) acts.append(h('a', { class: 'btn small', href: '#/aenderungen' }, 'Zu den Änderungsvorschlägen'));
        }
        return h('div', { class: 'card covrec' },
          h('div', { class: 'cov-thumb' }, coverImg(r.coverId, r.itemType, 'med')),
          h('div', { class: 'cov-main' },
            h('div', { class: 'cov-title' }, h('strong', null, r.title || '(ohne Titel)'), typeBadge(r.itemType), idLine ? h('span', { class: 'sub mono' }, idLine) : null),
            h('p', { class: 'muted' }, joinNice([r.creator, r.publisher, r.pubYear, copiesLine(r)])),
            h('div', null, !r.coverId ? [badge('ohne Titelbild', 'warn'), ' '] : null, waiting ? badge('Bildvorschlag wartet auf Bestätigung', 'warn') : null),
            acts, picker.fileIn),
          picker.el);
      }

      async function loadList() {
        try {
          const d = await api('GET', '/api/meta/covers?' + qs({ view: st.view, kind: st.kind, q: st.q, page: st.page - 1 }));
          clear(listBox);
          if (!d.records.length) { listBox.append(h('div', { class: 'card' }, emptyBox(COVER_EMPTY[st.view] || 'Keine Titel.'))); return; }
          d.records.forEach((r) => listBox.append(recordCard(r)));
          listBox.append(pager(listBox, d.total, d.page + 1, d.pageSize, (p) => { st.page = p; loadList(); window.scrollTo(0, 0); }));
        } catch (e) { clear(listBox); listBox.append(errorBox(e)); }
      }

      box.append(head, filterBox, listBox);
      try { await loadStatus(); } catch (e) { clear(head); head.append(errorBox(e)); return; }
      await loadList();
      loadImages();
    }

    // ------------------------------------------------------------------ Reiter „Titel bearbeiten“
    // Gemeinsame Katalogsätze (Buch, Zeitschrift, CD) von Hand ändern, unterstützt durch die Katalogquellen (SRU, Z39.50, Open Library,
    // Google Books). Liste → Bearbeitungsmaske (#/metadaten?tab=bearbeiten&id=…). Gespeichert wird wie bei Abgleich und Titelbildern:
    // Die Schulträger-Administration ändert sofort; Bibliotheksadmins reichen einen Vorschlag ein, den alle Schulen mit Exemplaren
    // bestätigen. Kennungen (ISBN, ISSN, EAN) bleiben hier unverändert. Das Titelbild lässt sich in der Maske über dieselbe Bildersuche
    // wie im Reiter „Titelbilder“ wählen (oder hochladen) und wird mit den Angaben gespeichert; ein erstes Titelbild gilt dabei sofort.
    const EDIT_VIEWS = [['all', 'Alle Titel'], ['nosummary', 'Ohne Zusammenfassung'], ['nocover', 'Ohne Titelbild'], ['noident', 'Ohne Kennung'], ['proposed', 'Vorschlag wartet']];
    const EDIT_COUNT_KEY = { all: 'all', nosummary: 'noSummary', nocover: 'noCover', noident: 'noIdent', proposed: 'proposed' };
    const EDIT_EMPTY = {
      all: 'Es gibt keine gemeinsamen Katalogsätze mit Exemplaren Ihrer Schule.',
      nosummary: 'Alle Titel haben eine Zusammenfassung.',
      nocover: 'Alle Titel haben ein Titelbild.',
      noident: 'Alle Titel haben eine ISBN, EAN oder ISSN.',
      proposed: 'Zu keinem Titel wartet ein Vorschlag auf Bestätigung.',
    };
    const EDIT_FIELDS = [
      { key: 'title', label: 'Titel', full: true },
      { key: 'creator', label: 'Autor / Hersteller' },
      { key: 'publisher', label: 'Verlag' },
      { key: 'pubYear', label: 'Erscheinungsjahr', hint: 'vierstellig, z. B. 2019', numeric: true },
      { key: 'edition', label: 'Auflage' },
      { key: 'pages', label: 'Seiten' },
      { key: 'language', label: 'Sprache' },
      { key: 'series', label: 'Reihe', full: true },
      { key: 'subjects', label: 'Schlagwörter', full: true, hint: 'durch Semikolon getrennt' },
      { key: 'description', label: 'Beschreibung (Klappentext)', short: 'Beschreibung', full: true, area: true },
    ];
    const SOURCE_MODES = [['auto', 'Automatisch'], ['isbn', 'ISBN'], ['issn', 'ISSN'], ['ean', 'EAN'], ['title', 'Titel'], ['any', 'Beliebiger Begriff']];
    const listState = { view: 'all', kind: '', q: '', page: 1 }; // bleibt beim Wechsel zwischen Liste und Maske erhalten
    const drafts = new Map(); // nicht gespeicherte Eingaben je Katalogsatz (nur bis zum Neuladen der Seite)
    const norm = (v) => String(v === null || v === undefined ? '' : v).trim();
    const looseKey = (s) => String(s).toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '');
    // Schlagwörter ergänzen statt ersetzen: nur, was noch nicht vorkommt, höchstens `max` Zeichen
    function mergeSubjects(current, external, max) {
      const have = new Set(String(current || '').split(/[;,]/).map(looseKey).filter(Boolean));
      const add = String(external || '').split(/[;,]/).map((t) => t.trim()).filter((t) => t && !have.has(looseKey(t)) && have.add(looseKey(t)));
      let out = norm(current);
      for (const t of add) {
        const next = out ? out + '; ' + t : t;
        if (next.length > max) break;
        out = next;
      }
      return out;
    }

    async function metaRecordsPanel(box, params) {
      const id = parseInt(params.get('id'), 10);
      if (id > 0) await metaRecordEditor(box, id);
      else await metaRecordList(box);
    }

    // ---- Liste
    async function metaRecordList(box) {
      const st = listState;
      const chipBox = h('div', { class: 'mm-chips', role: 'group', 'aria-label': 'Anzeige' });
      const filterBox = h('div', { class: 'toolbar' });
      const listBox = h('div');
      let kinds = [];
      let counts = null;
      let filtersDrawn = false;

      function drawChips() {
        clear(chipBox);
        EDIT_VIEWS.forEach(([v, label]) => {
          const n = counts ? counts[EDIT_COUNT_KEY[v]] : null;
          chipBox.append(h('button', { type: 'button', 'aria-pressed': st.view === v ? 'true' : 'false', onclick: () => { if (st.view !== v) { st.view = v; st.page = 1; loadList(); } } },
            label, n === null ? null : h('span', { class: 'n' }, String(n))));
        });
      }

      function recordRow(r) {
        const href = '#/metadaten?' + qs({ tab: 'bearbeiten', id: r.id });
        const ident = identLine(r);
        const flags = [];
        if (!r.hasSummary) flags.push(badge('ohne Zusammenfassung', 'warn'));
        if (!r.coverId) flags.push(badge('ohne Titelbild'));
        if (r.proposalId !== null && r.proposalId !== undefined) flags.push(badge('Vorschlag wartet auf Bestätigung', 'warn'));
        return h('div', { class: 'card mm-row' },
          h('a', { class: 'mm-thumb', href, tabindex: '-1', 'aria-hidden': 'true' }, coverImg(r.coverId, r.itemType, 'med')),
          h('div', { class: 'mm-main' },
            h('div', { class: 'mm-titleline' }, h('a', { class: 'mm-title', href }, r.title || '(ohne Titel)'), typeBadge(r.itemType), ident ? h('span', { class: 'sub mono' }, ident) : null),
            h('p', { class: 'muted' }, joinNice([r.creator, r.publisher, r.pubYear, copiesLine(r)])),
            flags.length ? h('div', { class: 'badges' }, flags) : null),
          h('a', { class: 'btn small primary', href, 'aria-label': `${r.title || 'Titel'} bearbeiten` }, 'Bearbeiten'));
      }

      async function loadList() {
        try {
          const d = await api('GET', '/api/meta/records?' + qs({ view: st.view, kind: st.kind, q: st.q, page: st.page - 1 }));
          counts = d.counts;
          kinds = d.kinds;
          drawChips();
          if (!filtersDrawn) { filtersDrawn = true; drawFilterBar(filterBox, st, null, kinds, loadList); } // nicht bei jeder Abfrage neu zeichnen (das Suchfeld würde den Fokus verlieren)
          clear(listBox);
          if (!d.records.length) { listBox.append(h('div', { class: 'card' }, emptyBox(st.q ? 'Keine Titel zur Suche gefunden.' : EDIT_EMPTY[st.view] || 'Keine Titel.'))); return; }
          d.records.forEach((r) => listBox.append(recordRow(r)));
          listBox.append(pager(listBox, d.total, d.page + 1, d.pageSize, (p) => { st.page = p; loadList(); window.scrollTo(0, 0); }));
        } catch (e) { clear(listBox); listBox.append(errorBox(e)); }
      }

      drawChips();
      box.append(
        h('p', { class: 'hint' }, isAdmin()
          ? 'Gezeigt werden die gemeinsamen Katalogsätze (Bücher, Zeitschriften, CDs) mit Exemplaren der gewählten Schule bzw. aller Schulen. Als Schulträger-Administration speichern Sie Änderungen sofort; die Schulen müssen nicht zustimmen.'
          : 'Gezeigt werden die gemeinsamen Katalogsätze (Bücher, Zeitschriften, CDs), von denen Ihre Schule Exemplare hat. Ihre Änderung ist ein Vorschlag, den alle Schulen mit Exemplaren dieses Titels bestätigen müssen (Seite „Änderungsvorschläge“).'),
        chipBox, filterBox, listBox);
      await loadList();
    }

    // ---- Bearbeitungsmaske
    async function metaRecordEditor(box, id) {
      const back = () => h('a', { class: 'btn small ghost', href: '#/metadaten?tab=bearbeiten' }, '‹ Alle Titel');
      let d;
      try { d = await api('GET', '/api/meta/records/' + id); } catch (e) { clear(box); box.append(back(), errorBox(e)); return; }
      const rec = d.record;
      const limits = d.limits;
      const inputs = {};
      const counters = {};
      const fieldEls = {};
      const fromSource = {}; // Feld → Quelle, aus der der aktuelle Wert stammt (für die Angabe im Vorschlag und im Protokoll)
      const appliedText = {}; // Feld → übernommener Text; ändert die Person ihn, stammt er nicht mehr (nur) aus der Quelle
      const sources = d.sources.map((s) => ({ ...s, state: 'idle', hits: [], message: '', total: 0 }));
      const original = (k) => norm(rec[k]);
      const isDirty = (k) => norm(inputs[k].value) !== original(k);
      const dirtyKeys = () => EDIT_FIELDS.map((f) => f.key).filter(isDirty);
      let pick = null; // gewähltes, noch nicht gespeichertes Titelbild: { id, via: 'search' | 'upload', label }
      const coverDirty = () => !!pick && pick.id !== rec.coverId;
      const saveLabel = d.direct ? 'Änderungen übernehmen' : 'Vorschlag einreichen';
      let seq = 0;

      // ---- Kopf
      const ident = identLine(rec);
      const head = h('div', { class: 'card mm-head' },
        h('div', { class: 'mm-thumb' }, coverImg(rec.coverId, rec.itemType, 'med')),
        h('div', { class: 'mm-main' },
          h('div', { class: 'mm-titleline' }, h('h2', null, rec.title), typeBadge(rec.itemType)),
          ident ? h('p', { class: 'mm-ident' }, ident.split(' · ').map((x) => h('span', { class: 'badge mono', title: 'Die Kennung bestimmt, welcher Titel gemeint ist, und lässt sich hier nicht ändern.' }, x))) : h('p', { class: 'muted' }, 'Dieser Titel hat keine ISBN, EAN oder ISSN.'),
          h('p', { class: 'muted' }, joinNice([plural(d.usage.copies, 'Exemplar', 'Exemplare') + ' an ' + plural(d.usage.schools, 'Schule', 'Schulen'), d.usage.ownCopies ? plural(d.usage.ownCopies, 'Exemplar', 'Exemplare') + ' in der gewählten Schule' : null, rec.updatedAt ? 'zuletzt geändert am ' + fmtDate(rec.updatedAt) : null]))),
        h('div', { class: 'mm-headact' },
          h('a', { class: 'btn small', href: '#/aenderungen' }, 'Änderungsvorschläge')));

      const banners = [];
      if (d.proposal) {
        banners.push(h('div', { class: 'card mm-banner', role: 'status' },
          h('strong', null, 'Zu diesem Titel wartet ein Vorschlag auf Bestätigung. '),
          `${d.proposal.by ? 'Eingereicht von ' + d.proposal.by + ' ' : ''}(${d.proposal.fields.map((f) => f.label).join(', ') || 'Änderung'}). `,
          d.direct ? 'Wenn Sie jetzt speichern, gilt er als ersetzt.' : 'Solange darüber nicht entschieden ist, lässt sich kein weiterer Vorschlag einreichen.', ' ',
          h('a', { href: '#/aenderungen' }, 'Zu den Änderungsvorschlägen')));
      }
      const draft = drafts.get(id);
      const useDraft = !!(draft && draft.version === rec.version);

      // ---- Formular
      const grid = h('div', { class: 'form-grid mm-form' });
      EDIT_FIELDS.forEach((f) => {
        const max = limits[f.key];
        const attrs = { maxlength: max, autocomplete: 'off', value: original(f.key) };
        if (f.numeric) { attrs.inputmode = 'numeric'; attrs.pattern = '[0-9]{4}'; }
        const input = f.area ? h('textarea', { ...attrs, rows: 6 }) : h('input', { type: 'text', ...attrs });
        inputs[f.key] = input;
        const reset = h('button', { class: 'btn small ghost mm-reset', type: 'button', hidden: true, 'aria-label': `${f.label} zurücksetzen`, title: 'Auf den gespeicherten Wert zurücksetzen', onclick: () => { input.value = original(f.key); delete fromSource[f.key]; changed(); } }, '↺ zurücksetzen');
        counters[f.key] = h('span', { class: 'mm-count' });
        const fld = field(f.label, input, null, 'mm-field' + (f.full ? ' full' : ''));
        fld.append(h('div', { class: 'mm-fieldfoot' }, h('span', { class: 'hint' }, f.hint || ''), counters[f.key], reset));
        fieldEls[f.key] = { el: fld, reset };
        input.addEventListener('input', () => {
          if (fromSource[f.key] && norm(input.value) !== appliedText[f.key]) delete fromSource[f.key];
          changed(false);
        });
        grid.append(fld);
      });

      const dirtyInfo = h('span', { class: 'mm-dirty', 'aria-live': 'polite' });
      const saveBtn = h('button', { class: 'btn primary', type: 'button', disabled: true }, saveLabel);
      const undoBtn = h('button', { class: 'btn', type: 'button', disabled: true, onclick: () => { EDIT_FIELDS.forEach((f) => { inputs[f.key].value = original(f.key); delete fromSource[f.key]; }); pick = null; changed(); } }, 'Alles zurücksetzen');
      const blocked = !d.direct && !!d.proposal;

      // ---- Titelbild: Bildersuche und Hochladen wie im Reiter „Titelbilder“. Das gewählte Bild steht zunächst nur in der Maske und wird
      // mit den Angaben gespeichert. Regeln wie dort: Ein erstes Titelbild gilt sofort (auch neben einem offenen Vorschlag); ein vorhandenes
      // zu ersetzen gehört für Bibliotheksadmins zum Vorschlag und ist deshalb gesperrt, solange schon einer offen ist.
      const firstCover = !d.direct && !rec.coverId;
      const coverLocked = blocked && !!rec.coverId;
      const coverPic = h('div', { class: 'mm-coverpic' });
      const coverInfo = h('p', { class: 'mm-coverinfo', 'aria-live': 'polite' });
      const coverReset = h('button', { class: 'btn small ghost mm-reset', type: 'button', hidden: true, 'aria-label': 'Titelbild zurücksetzen', title: 'Das gewählte Bild verwerfen', onclick: () => { pick = null; changed(); } }, '↺ zurücksetzen');
      const picker = coverPicker(rec, (imageId, info) => {
        const same = imageId === rec.coverId;
        pick = same ? null : { id: imageId, via: info.via, label: info.label };
        changed();
        if (same) toast('Dieses Bild ist bereits das Titelbild.');
        coverField.scrollIntoView({ block: 'center' }); // die Auswahl ist zu: das Feld mit dem neuen Bild und dem Hinweis „noch nicht gespeichert“ zeigen
      }, {
        closeOnPick: true,
        current: () => ({ title: norm(inputs.title.value) || rec.title, creator: norm(inputs.creator.value) }),
        note: 'Ein Klick übernimmt das Bild in die Maske. Gespeichert wird es erst mit dem Speichern-Knopf.',
      });
      const coverRule = d.direct ? null
        : firstCover ? 'Ein erstes Titelbild gilt mit dem Speichern sofort für alle Schulen, es muss niemand zustimmen.'
        : coverLocked ? 'Solange über den offenen Vorschlag nicht entschieden ist, lässt sich das Titelbild nicht ersetzen.'
        : d.usage.schools > 1 ? 'Ein neues Titelbild gehört zu Ihrem Vorschlag: Es ersetzt das bisherige, sobald alle Schulen mit diesem Titel bestätigt haben.'
        : null;
      const coverField = h('div', { class: 'field mm-field mm-cover full', role: 'group', 'aria-label': 'Titelbild' },
        h('div', { class: 'mm-label' }, 'Titelbild'),
        h('div', { class: 'mm-coverrow' }, coverPic,
          h('div', { class: 'mm-coverside' }, coverInfo,
            h('div', { class: 'toolbar' },
              d.imagesEnabled ? h('button', { class: 'btn small', type: 'button', disabled: coverLocked, onclick: () => picker.search() }, rec.coverId ? 'Anderes Bild suchen …' : 'Bild suchen …') : null,
              h('button', { class: 'btn small', type: 'button', disabled: coverLocked, onclick: () => picker.upload() }, 'Bild hochladen …'),
              coverReset),
            coverRule ? h('p', { class: 'hint' }, coverRule) : null,
            d.imagesEnabled ? null : h('p', { class: 'hint' }, 'Die Bildersuche ist ausgeschaltet (Library.Metadata.Images.Enabled). Bilder lassen sich weiterhin hochladen.'))),
        picker.fileIn, picker.el);
      grid.prepend(coverField);
      let shownCover; // nur neu zeichnen, wenn sich das Bild ändert (changed() läuft bei jedem Tastendruck)
      function drawCover() {
        const dirty = coverDirty();
        const show = dirty ? pick.id : rec.coverId;
        if (show !== shownCover) { shownCover = show; clear(coverPic); coverPic.append(coverImg(show, rec.itemType, 'mmpic')); }
        coverField.classList.toggle('mm-changed', dirty);
        coverReset.hidden = !dirty;
        if (dirty) coverInfo.textContent = `Neues Titelbild gewählt (${pick.via === 'upload' ? 'eigene Datei' : joinNice(['Bildersuche', pick.label])}) – noch nicht gespeichert.`;
        else coverInfo.textContent = rec.coverId ? 'Gespeichertes Titelbild.' : 'Dieser Titel hat noch kein Titelbild.';
      }
      const policy = d.direct
        ? 'Als Schulträger-Administration speichern Sie direkt: Die Angaben gelten sofort für alle Schulen. Ein offener Vorschlag zu diesem Titel gilt dann als ersetzt.'
        : d.usage.schools > 1
          ? `Ihre Änderung wird als Vorschlag eingereicht und übernommen, sobald alle ${d.usage.schools} Schulen mit diesem Titel bestätigt haben. Ihre Schule bestätigt mit dem Vorschlag.`
          : 'Nur Ihre Schule hat Exemplare dieses Titels: Die Änderung gilt sofort, es muss niemand zustimmen.';
      const saveBar = h('div', { class: 'mm-savebar' },
        h('div', { class: 'mm-savetext' }, dirtyInfo, blocked ? h('span', { class: 'hint' }, 'Es liegt bereits ein offener Vorschlag vor; weitere Änderungen sind erst nach der Entscheidung möglich.' + (firstCover ? ' Ein Titelbild können Sie trotzdem speichern.' : '')) : null),
        h('div', { class: 'toolbar' }, undoBtn, saveBtn));

      function changed(immediate = true) {
        const keys = dirtyKeys();
        EDIT_FIELDS.forEach((f) => {
          const dirty = keys.includes(f.key);
          fieldEls[f.key].el.classList.toggle('mm-changed', dirty);
          fieldEls[f.key].reset.hidden = !dirty;
          const len = inputs[f.key].value.length;
          counters[f.key].textContent = limits[f.key] && (len > limits[f.key] * 0.8 || f.area) ? `${len} / ${limits[f.key]}` : '';
          counters[f.key].classList.toggle('over', !!limits[f.key] && len > limits[f.key]);
        });
        drawCover();
        const withCover = coverDirty();
        const n = keys.length + (withCover ? 1 : 0);
        const onlyFirstCover = firstCover && withCover && !keys.length; // gilt sofort, auch neben einem offenen Vorschlag
        const titleEmpty = !norm(inputs.title.value);
        dirtyInfo.textContent = n ? `${plural(n, 'Angabe', 'Angaben')} geändert` : 'Keine Änderungen';
        dirtyInfo.classList.toggle('on', n > 0);
        saveBtn.textContent = onlyFirstCover ? 'Titelbild speichern' : saveLabel;
        saveBtn.disabled = !n || titleEmpty || (blocked && !onlyFirstCover);
        undoBtn.disabled = !n;
        if (n) drafts.set(id, { version: rec.version, values: Object.fromEntries(keys.map((k) => [k, inputs[k].value])), pick: withCover ? pick : null });
        else drafts.delete(id);
        if (immediate) drawHits(); else redrawHits();
      }

      // ---- Quellen
      const modeSel = select(SOURCE_MODES, d.query.mode, null, { 'aria-label': 'Suchart' });
      const queryIn = h('input', { type: 'search', class: 'grow', maxlength: '200', autocomplete: 'off', value: d.query.query, 'aria-label': 'Suchbegriff für die Katalogquellen', onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); askSources(); } } });
      const authorIn = h('input', { type: 'search', maxlength: '100', autocomplete: 'off', placeholder: 'Autor (optional)', 'aria-label': 'Autor (optional)', onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); askSources(); } } });
      const askBtn = h('button', { class: 'btn primary', type: 'button', onclick: () => askSources() }, 'Quellen abfragen');
      const hitsBox = h('div', { class: 'mm-hits' });
      const live = h('p', { class: 'sr-only', role: 'status', 'aria-live': 'polite' });
      const redrawHits = debounce(() => drawHits(), 250);

      // Steht der Wert der Quelle schon im Formular? (Schlagwörter: wenn nichts Neues mehr zu ergänzen ist)
      function isApplied(key, val) {
        const cur = norm(inputs[key].value);
        if (key === 'subjects' && cur) return mergeSubjects(cur, val, limits.subjects || 500) === cur;
        return cur === val;
      }
      function apply(key, text, label, mode) {
        const next = mode === 'merge' ? mergeSubjects(inputs[key].value, text, limits[key] || 500) : String(text).slice(0, limits[key] || 100000);
        inputs[key].value = next;
        fromSource[key] = label;
        appliedText[key] = norm(next);
        changed();
      }

      function fieldBlock(hit, f) {
        const key = f.key;
        const state = hit.states[key];
        const val = hit.values[key];
        const cur = rec[key];
        const isSubjects = key === 'subjects' && norm(inputs[key].value);
        const done = isApplied(key, val);
        const long = key === 'description';
        const act = done
          ? h('span', { class: 'mm-done' }, '✓ übernommen')
          : h('button', { class: 'btn small', type: 'button', onclick: () => apply(key, val, hit.source, isSubjects ? 'merge' : 'set'), 'aria-label': `${f.label} aus ${hit.source} ${isSubjects ? 'ergänzen' : 'übernehmen'}` }, isSubjects ? 'Ergänzen' : 'Übernehmen');
        return h('div', { class: 'mm-sf' },
          h('div', { class: 'mm-sf-head' }, h('strong', null, f.short || f.label), state === 'fill' ? badge('füllt Lücke', 'ok') : badge('weicht ab', 'warn'), act),
          state === 'diff' ? h('div', { class: 'mm-sf-line' }, h('span', { class: 'sub' }, 'bisher'), h('div', { class: 'syncval' + (long ? ' long' : '') }, norm(cur) || '(leer)')) : null,
          h('div', { class: 'mm-sf-line' }, h('span', { class: 'sub' }, 'Quelle'), h('div', { class: 'syncval chg-new' + (long ? ' long' : '') }, val)));
      }

      function hitCard(hit) {
        const rows = EDIT_FIELDS.filter((f) => hit.states[f.key] === 'fill' || hit.states[f.key] === 'diff');
        const same = EDIT_FIELDS.filter((f) => hit.states[f.key] === 'same').length;
        const open = (f) => !isApplied(f.key, hit.values[f.key]);
        const fills = rows.filter((f) => hit.states[f.key] === 'fill' && !norm(inputs[f.key].value));
        const all = rows.filter(open);
        const ids = identLine(hit);
        return h('div', { class: 'mm-hit' },
          h('div', { class: 'mm-hit-head' },
            h('strong', null, hit.title || '(ohne Titel)'),
            hit.match === 'identifier' ? badge('Kennung stimmt', 'ok') : h('span', { class: 'badge warn', title: 'Die Kennung stimmt nicht oder fehlt. Bitte prüfen Sie, ob es derselbe Titel ist.' }, 'nur Titel ähnlich')),
          h('p', { class: 'muted' }, joinNice([hit.creator, hit.pubYear, ids])),
          rows.length ? h('div', { class: 'mm-sfs' }, rows.map((f) => fieldBlock(hit, f))) : h('p', { class: 'hint' }, same ? 'Alle Angaben dieser Quelle stimmen mit dem Katalogsatz überein.' : 'Diese Quelle liefert keine verwertbaren Angaben.'),
          rows.length && same ? h('p', { class: 'hint' }, `${plural(same, 'weitere Angabe stimmt', 'weitere Angaben stimmen')} überein.`) : null,
          rows.length ? h('div', { class: 'toolbar' },
            h('button', { class: 'btn small', type: 'button', disabled: !fills.length, onclick: () => fills.forEach((f) => apply(f.key, hit.values[f.key], hit.source, 'set')) }, `Leere Felder füllen (${fills.length})`),
            h('button', { class: 'btn small', type: 'button', disabled: !all.length, title: 'Auch abweichende Angaben übernehmen; Schlagwörter werden ergänzt.', onclick: () => all.forEach((f) => apply(f.key, hit.values[f.key], hit.source, f.key === 'subjects' && norm(inputs.subjects.value) ? 'merge' : 'set')) }, `Alles übernehmen (${all.length})`)) : null);
      }

      function drawHits() {
        clear(hitsBox);
        if (!d.metaEnabled) { hitsBox.append(h('p', { class: 'hint' }, 'Die Katalogdaten-Abfrage ist ausgeschaltet (Library.Metadata.Enabled). Sie können die Angaben trotzdem von Hand ändern.')); return; }
        if (!sources.length) { hitsBox.append(h('p', { class: 'hint' }, 'Für diese Grundart ist keine Katalogquelle eingerichtet. Sie können die Angaben von Hand ändern.')); return; }
        if (sources.every((s) => s.state === 'idle')) { hitsBox.append(h('p', { class: 'hint' }, 'Fragen Sie die Katalogquellen nach diesem Titel. Sie sehen dann je Quelle, welche Angaben eine Lücke füllen oder abweichen, und übernehmen sie einzeln ins Formular. Gespeichert wird erst mit „' + saveLabel + '“.')); return; }
        sources.forEach((s) => {
          let status;
          if (s.state === 'loading') status = h('span', { class: 'muted' }, 'wird abgefragt …');
          else if (s.state === 'error') status = badge('Fehler', 'bad');
          else status = badge(plural(s.hits.length, 'Treffer', 'Treffer'), s.hits.length ? 'ok' : '');
          hitsBox.append(h('section', { class: 'mm-src' },
            h('div', { class: 'mm-src-head' }, h('h3', null, s.label), h('span', { class: 'sub' }, s.protocol), status),
            s.state === 'error' ? h('p', { class: 'form-error' }, s.message) : null,
            s.state === 'ok' && !s.hits.length ? h('p', { class: 'hint' }, 'Diese Quelle kennt keinen passenden Titel. Ändern Sie den Suchbegriff oder die Suchart.') : null,
            s.state === 'ok' ? s.hits.map(hitCard) : null));
        });
      }

      async function askSources() {
        if (!sources.length) return;
        if (norm(queryIn.value).length < 2) { toast('Bitte geben Sie mindestens zwei Zeichen als Suchbegriff ein.', true); return; }
        const my = ++seq;
        const body = { mode: modeSel.value, query: norm(queryIn.value), author: norm(authorIn.value) };
        sources.forEach((s) => { s.state = 'loading'; s.hits = []; s.message = ''; });
        askBtn.disabled = true;
        live.textContent = 'Die Katalogquellen werden abgefragt …';
        drawHits();
        await Promise.all(sources.map(async (s) => {
          try {
            const r = await api('POST', `/api/meta/records/${id}/suggest`, { source: s.id, ...body });
            if (my !== seq) return;
            s.state = 'ok'; s.hits = r.hits; s.total = r.total;
          } catch (e) { if (my !== seq) return; s.state = 'error'; s.message = e.message; }
          drawHits();
        }));
        if (my === seq) {
          askBtn.disabled = false;
          const n = sources.reduce((a, s) => a + s.hits.length, 0);
          live.textContent = `Abfrage beendet: ${plural(n, 'Treffer', 'Treffer')} in ${plural(sources.length, 'Quelle', 'Quellen')}.`;
        }
      }

      // ---- Speichern
      saveBtn.addEventListener('click', () => busy(saveBtn, async () => {
        const keys = dirtyKeys();
        const fields = Object.fromEntries(keys.map((k) => [k, norm(inputs[k].value)]));
        const withCover = coverDirty();
        if (withCover) fields.coverId = pick.id;
        const used = [...new Set([...keys.map((k) => fromSource[k]), withCover && pick.via === 'search' ? 'Bildersuche' : null].filter(Boolean))];
        let res;
        try { res = await api('PUT', '/api/meta/records/' + id, { version: rec.version, fields, sources: used }); } catch (e) {
          if (e.code === 'meta_changed') {
            if (await confirmBox('Der Titel wurde inzwischen geändert', e.message + ' Ihre Eingaben gehen beim Neuladen verloren.', 'Neu laden')) { drafts.delete(id); await render(); return; }
            saveBtn.disabled = false;
            return;
          }
          throw e;
        }
        if (res.unchanged) toast('Es gibt keine Änderungen gegenüber dem gespeicherten Titel.');
        else if (res.direct) toast('Gespeichert. Als Schulträger-Administration brauchen Sie dafür keine Zustimmung der Schulen; die neuen Angaben gelten sofort.');
        else if (res.coverSet && !res.proposalId) toast('Titelbild gespeichert. Alle Schulen mit diesem Titel sehen es sofort.');
        else if (res.coverSet && !res.applied) toast('Das Titelbild gilt sofort für alle Schulen. Die übrigen Angaben sind als Vorschlag eingereicht und werden übernommen, sobald alle beteiligten Schulen bestätigt haben.');
        else if (res.applied) toast('Gespeichert: Es ist keine andere Schule betroffen, die Angaben gelten sofort.');
        else toast('Vorschlag eingereicht. Er wird übernommen, sobald alle beteiligten Schulen bestätigt haben.');
        drafts.delete(id);
        refreshChangeBadge();
        await render();
      }));

      // ---- Zusammenbau
      const guard = (e) => {
        if (!root.isConnected) { window.removeEventListener('beforeunload', guard); return; }
        if (dirtyKeys().length || coverDirty()) { e.preventDefault(); e.returnValue = ''; }
      };
      const root = h('div', { class: 'mm-editor' },
        h('div', { class: 'toolbar' }, back()), head, banners,
        h('div', { class: 'mm-edit' },
          h('div', { class: 'card mm-formcard' }, h('h3', null, 'Angaben'), h('p', { class: 'hint' }, policy), grid, saveBar),
          h('div', { class: 'card mm-srccard' },
            h('h3', null, 'Katalogquellen'),
            h('p', { class: 'hint' }, 'Quellen: ' + (sources.length ? sources.map((s) => s.label).join(', ') : 'keine eingerichtet') + '.'),
            h('div', { class: 'metarow' }, modeSel, queryIn), h('div', { class: 'metarow' }, authorIn, askBtn),
            live, hitsBox)));
      window.addEventListener('beforeunload', guard);
      if (useDraft) {
        Object.entries(draft.values).forEach(([k, v]) => { if (inputs[k]) inputs[k].value = v; });
        if (draft.pick) pick = draft.pick;
        root.prepend(h('div', { class: 'card mm-banner', role: 'status' }, 'Ihre nicht gespeicherten Eingaben zu diesem Titel wurden wiederhergestellt. ',
          h('button', { class: 'btn small', type: 'button', onclick: () => { drafts.delete(id); render(); } }, 'Verwerfen')));
      }
      clear(box);
      box.append(root);
      window.scrollTo(0, 0);
      changed();

      async function render() {
        const parent = box;
        await metaRecordEditor(parent, id);
      }
    }

    async function viewMetaManager(box, params) {
      const tabsDef = [['bearbeiten', 'Titel bearbeiten'], ['abgleich', 'Abgleich'], ['titelbilder', 'Titelbilder']];
      if (isAdmin()) tabsDef.push(['zwischenspeicher', 'Zwischenspeicher']);
      let tab = params.get('tab');
      if (!tabsDef.some(([id]) => id === tab)) tab = 'bearbeiten';
      const tabs = h('div', { class: 'tabs', role: 'tablist' });
      tabsDef.forEach(([id, label]) => tabs.append(h('button', { type: 'button', role: 'tab', 'aria-selected': tab === id ? 'true' : 'false', onclick: () => { if (tab !== id) location.hash = '#/metadaten?tab=' + id; } }, label)));
      const body = h('div');
      const editing = tab === 'bearbeiten' && parseInt(params.get('id'), 10) > 0;
      box.append(...[h('h1', null, 'Metadaten-Manager'),
        editing ? null : h('p', { class: 'muted' }, 'Hier pflegen Sie die gemeinsamen Katalogdaten: Unter „Titel bearbeiten“ ändern Sie Angaben und Titelbild von Hand und holen sich Vorschläge aus den Katalogquellen. Der Abgleich vergleicht Titel, Verlag, Zusammenfassung (Klappentext) und weitere Angaben regelmäßig mit offenen Katalogquellen. Unter „Titelbilder“ suchen Sie Cover und Bilder. Nichts wird ohne Entscheidung geändert.'),
        editing ? null : (tabsDef.length > 1 ? tabs : null), body].filter(Boolean));
      if (tab === 'zwischenspeicher') await metaCachePanel(body);
      else if (tab === 'titelbilder') await metaCoverPanel(body);
      else if (tab === 'abgleich') await metaSyncPanel(body);
      else await metaRecordsPanel(body, params);
    }

    async function metaSyncPanel(box) {
      const st = { view: 'open', kind: '', q: '', page: 1 };
      const head = h('div');
      const listBox = h('div');
      const filterBox = h('div', { class: 'toolbar' });
      let timer = null;
      let wasRunning = false;
      let filtersDrawn = false;
      let status = null;

      const resultText = { diff: 'Unterschiede gefunden.', same: 'Alle Angaben stimmen mit den Quellen überein.', notfound: 'Die Quellen kennen diesen Titel nicht.' };

      async function loadStatus() {
        clearTimeout(timer);
        const d = await api('GET', '/api/meta/sync/status');
        status = d;
        drawHead();
        if (!filtersDrawn) { filtersDrawn = true; drawFilters(); } // nicht bei jeder Abfrage neu zeichnen (das Suchfeld würde den Fokus verlieren)
        if (wasRunning && !d.job.running) loadList();
        wasRunning = !!d.job.running;
        if (d.job.running) timer = setTimeout(() => { if (head.isConnected) loadStatus().catch(() => { /* Anzeige nur eine Hilfe */ }); }, 2000);
      }

      function drawHead() {
        const d = status;
        const c = d.counts;
        const j = d.job;
        const syncKinds = d.kinds.filter((k) => k.metaSync);
        const runBtn = h('button', { class: 'btn', type: 'button', disabled: j.running || !d.enabled || !syncKinds.length, onclick: async () => {
          try { await api('POST', '/api/meta/sync/run', {}); toast('Der Abgleich läuft im Hintergrund.'); await loadStatus(); } catch (e) { toast(e.message, true); }
        } }, 'Jetzt abgleichen');
        let jobLine;
        if (j.running) jobLine = h('p', { 'aria-live': 'polite' }, `Abgleich läuft: ${j.done} von ${j.total} Titeln geprüft …`);
        else if (j.ended) jobLine = h('p', { class: j.ok === false ? 'form-error' : 'hint', 'aria-live': 'polite' }, `Letzter Lauf (${j.trigger === 'night' ? 'nächtlich' : 'von Hand'}) am ${fmtDateTime(j.ended)}: ${j.message}`);
        else jobLine = h('p', { class: 'hint' }, j.message);
        clear(head);
        head.append(h('div', { class: 'card' },
          !d.enabled ? h('p', { class: 'form-error' }, 'Der Abgleich ist ausgeschaltet (Library.Metadata.Enabled bzw. Library.Metadata.Sync.Enabled in der Konfiguration).') : null,
          syncKinds.length
            ? h('p', null, 'Abgleich eingeschaltet für: ', syncKinds.map((k) => [badge(k.label, 'ok'), ' ']), ' Geprüft werden gemeinsame Katalogsätze mit ISBN, EAN oder ISSN.')
            : h('p', null, 'Der Abgleich ist für keine Grundart eingeschaltet. ', isAdmin() ? h('a', { href: '#/grundarten' }, 'Auf der Seite „Grundarten“ einschalten') : 'Der Schulträger schaltet ihn je Grundart auf der Seite „Grundarten“ ein.'),
          h('div', { class: 'stats' },
            statTile(c.eligible, 'prüfbare Titel'), statTile(c.unchecked, 'noch nicht geprüft'), statTile(c.open, 'mit Unterschieden'),
            statTile(c.proposed, 'Vorschläge warten auf Bestätigung'), statTile(c.dismissed, 'verworfen'), statTile(c.noSummary, 'ohne Zusammenfassung')),
          h('p', { class: 'hint' }, `Automatischer Lauf täglich ab ${d.runHour}:00 Uhr (Serverzeit): Jeder Titel wird höchstens alle ${d.intervalDays} Tage geprüft, je Lauf höchstens ${d.maxPerRun} Titel. Verglichen werden Titel, Autor, Verlag, Erscheinungsjahr, Auflage, Reihe, Umfang, Sprache, Schlagwörter und die Zusammenfassung.`),
          jobLine,
          h('div', { class: 'toolbar' }, runBtn,
            h('a', { class: 'btn', href: '#/aenderungen' }, 'Änderungsvorschläge ansehen')),
          h('p', { class: 'hint' }, isAdmin()
            ? 'Als Schulträger-Administration übernehmen Sie die gewählten Angaben sofort: Die Schulen müssen nicht zustimmen, ihre Exemplare zeigen die neuen Angaben gleich. Bibliotheksadmins der Schulen reichen dagegen einen Vorschlag ein, den alle Schulen mit dem Titel bestätigen müssen; einen offenen Vorschlag können Sie unter „Änderungsvorschläge“ ebenfalls ohne Zustimmung der Schulen übernehmen.'
            : d.adminVotes
            ? 'Ein Vorschlag wird übernommen, sobald alle Schulen, die den Titel besitzen, bestätigt haben; die einreichende Schule bestätigt mit dem Vorschlag. Die Schulträger-Administration darf für eine Schule bestätigen. Eine Ablehnung beendet den Vorschlag.'
            : 'Ein Vorschlag wird übernommen, sobald alle Schulen, die den Titel besitzen, bestätigt haben; die einreichende Schule bestätigt mit dem Vorschlag. Die Bestätigung geben die Bibliotheksadmins der Schulen ab. Eine Ablehnung beendet den Vorschlag.')));
      }

      const drawFilters = () => drawFilterBar(filterBox, st, SYNC_VIEWS, (status ? status.kinds : []).filter((k) => k.metaSync), loadList);

      async function refresh() { await Promise.all([loadStatus(), loadList()]); }

      function valueBox(f, v) {
        const t = fmtSyncValue(v);
        if (!t) return h('span', { class: 'muted' }, '(leer)');
        return h('div', { class: 'syncval' + (f.key === 'description' ? ' long' : '') }, t);
      }

      function recordCard(r) {
        const open = r.state === 'open';
        const checks = new Map();
        const idLine = identLine(r);
        let stBadge;
        if (r.state === 'proposed') stBadge = badge('Vorschlag wartet auf Bestätigung', 'warn');
        else if (r.state === 'open') stBadge = badge('Unterschiede', 'warn');
        else if (r.state === 'dismissed') stBadge = badge('verworfen');
        else if (r.status === 'same') stBadge = badge('stimmt überein', 'ok');
        else if (r.status === 'notfound') stBadge = badge('in den Quellen nicht gefunden');
        else if (r.status === 'error') stBadge = badge('Prüfung fehlgeschlagen', 'bad');
        else stBadge = badge('noch nicht geprüft');
        const lastChecked = r.checkedAt || r.syncCheckedAt;

        const checkBtn = h('button', { class: 'btn small', type: 'button', title: 'Diesen Titel jetzt mit den Quellen vergleichen' }, r.status === 'unchecked' || !lastChecked ? 'Jetzt prüfen' : 'Erneut prüfen');
        checkBtn.addEventListener('click', () => busy(checkBtn, async () => {
          const res = await api('POST', '/api/meta/sync/check', { recordId: r.recordId });
          toast(resultText[res.result] || 'Die Prüfung ist abgeschlossen.');
          await refresh();
        }));

        let fieldsTable = null;
        if ((open || r.state === 'dismissed') && r.fields.length) {
          fieldsTable = h('div', { class: 'table-wrap' }, h('table', { class: 'data compact synctbl' },
            h('thead', null, h('tr', null, open ? h('th', null, h('span', { class: 'sr-only' }, 'Übernehmen')) : null, h('th', null, 'Angabe'), h('th', null, 'Bisher'), h('th', null, 'Quelle'))),
            h('tbody', null, r.fields.map((f) => {
              let cell = null;
              if (open) {
                const cb = h('input', { type: 'checkbox', checked: !!f.empty, 'aria-label': `${f.label} übernehmen` });
                checks.set(f.key, cb);
                cell = h('td', null, cb);
              }
              return h('tr', null, cell,
                h('th', { scope: 'row' }, f.label, f.empty ? h('span', { class: 'sub' }, 'bisher leer') : null),
                h('td', null, valueBox(f, f.current)),
                h('td', { class: 'chg-new' }, valueBox(f, f.external)));
            }))));
        }

        const acts = h('div', { class: 'toolbar' });
        if (open) {
          const propBtn = h('button', { class: 'btn primary small', type: 'button', title: isAdmin() ? 'Die gewählten Angaben werden sofort übernommen, die Schulen müssen nicht zustimmen.' : null }, isAdmin() ? 'Änderung übernehmen' : 'Vorschlag erstellen');
          propBtn.addEventListener('click', () => {
            const fields = [...checks.entries()].filter(([, cb]) => cb.checked).map(([k]) => k);
            if (!fields.length) { toast('Bitte wählen Sie mindestens eine Angabe aus.', true); return; }
            busy(propBtn, async () => {
              const res = await api('POST', '/api/meta/sync/propose', { recordId: r.recordId, fields });
              toast(res.direct ? 'Die Änderung wurde übernommen. Als Schulträger-Administration brauchen Sie dafür keine Zustimmung der Schulen.' : res.applied ? 'Die Änderung wurde übernommen: Es ist keine andere Schule betroffen.' : 'Vorschlag eingereicht. Er wird übernommen, sobald alle beteiligten Schulen bestätigt haben.');
              await refresh();
            });
          });
          const dismissBtn = h('button', { class: 'btn small', type: 'button', title: 'Dieses Ergebnis verwerfen. Es erscheint erst wieder, wenn die Quellen etwas anderes liefern.' }, 'Verwerfen');
          dismissBtn.addEventListener('click', () => busy(dismissBtn, async () => { await api('POST', '/api/meta/sync/dismiss', { recordId: r.recordId }); toast('Ergebnis verworfen.'); await refresh(); }));
          acts.append(propBtn, dismissBtn, checkBtn);
        } else if (r.state === 'dismissed') {
          const undoBtn = h('button', { class: 'btn small', type: 'button' }, 'Wieder öffnen');
          undoBtn.addEventListener('click', () => busy(undoBtn, async () => { await api('POST', '/api/meta/sync/dismiss', { recordId: r.recordId, undo: true }); await refresh(); }));
          acts.append(undoBtn, checkBtn);
        } else if (r.state === 'proposed') {
          acts.append(h('a', { class: 'btn small', href: '#/aenderungen' }, 'Zu den Änderungsvorschlägen'));
        } else {
          acts.append(checkBtn);
        }

        return h('div', { class: 'card chgcard syncrec' },
          h('div', { class: 'chg-head' },
            h('div', null, h('strong', null, r.title || '(ohne Titel)'), ' ', typeBadge(r.itemType), ' ', idLine ? h('span', { class: 'sub mono' }, idLine) : null),
            h('div', null, !r.hasSummary ? [badge('ohne Zusammenfassung', 'warn'), ' '] : null, stBadge)),
          h('p', { class: 'muted' }, joinNice([
            r.creator, copiesLine(r),
            lastChecked ? 'geprüft am ' + fmtDate(lastChecked) : null,
            r.sources && r.sources.length ? 'Quellen: ' + r.sources.join(', ') : null])),
          r.message && r.state !== 'open' ? h('p', { class: r.status === 'error' ? 'form-error' : 'hint' }, r.message) : null,
          fieldsTable, acts.children.length ? acts : null);
      }

      async function loadList() {
        try {
          const d = await api('GET', '/api/meta/sync?' + qs({ view: st.view, kind: st.kind, q: st.q, page: st.page - 1 }));
          clear(listBox);
          if (!d.records.length) { listBox.append(h('div', { class: 'card' }, emptyBox(SYNC_EMPTY[st.view] || 'Keine Titel.'))); return; }
          d.records.forEach((r) => listBox.append(recordCard(r)));
          listBox.append(pager(listBox, d.total, d.page + 1, d.pageSize, (p) => { st.page = p; loadList(); window.scrollTo(0, 0); }));
        } catch (e) { clear(listBox); listBox.append(errorBox(e)); }
      }

      box.append(head, filterBox, listBox);
      try { await loadStatus(); } catch (e) { clear(head); head.append(errorBox(e)); return; }
      await loadList();
    }

    return { view: viewMetaManager };
  };
}());
