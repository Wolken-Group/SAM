-- S.A.M. – Schul-Ausleih- und Medienverwaltung (früher „LeihMa“, davor „Bibliothek“) – Datenbankschema (PostgreSQL 16)
--
-- Idempotent: kann beliebig oft ausgeführt werden (CREATE ... IF NOT EXISTS).
-- Anwendung (als Datenbank-Eigentümer):
--   psql -h 127.0.0.1 -U bibliothek -d bibliothek -v ON_ERROR_STOP=1 -f db/schema.sql
--
-- Mandantenfähigkeit:
--   * Jede Schule ist ein Mandant (tenants). Medien (items) und Ausleihen gehören genau
--     einem Mandanten, die Trennung erzwingt die Anwendungsschicht (tenant_id in jeder Abfrage).
--   * Die Inventarnummer (items.inv_no) ist dagegen GLOBAL eindeutig (Primärschlüssel über
--     alle Mandanten) und wird aus einer globalen Sequenz vergeben.

SET client_min_messages = warning;

BEGIN;

CREATE EXTENSION IF NOT EXISTS pg_trgm;   -- schnelle Teilstring-Suche (LIKE '%abc%')

CREATE TABLE IF NOT EXISTS schema_version (
    version    integer     PRIMARY KEY,
    applied_at timestamptz NOT NULL DEFAULT now()
);

-- ---------------------------------------------------------------------------
-- Mandanten (Schulen)
-- ---------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS tenants (
    id                   text        PRIMARY KEY CHECK (id ~ '^[a-z0-9][a-z0-9-]{1,38}$'),
    name                 text        NOT NULL CHECK (length(name) BETWEEN 2 AND 120),
    short_name           text        NOT NULL CHECK (length(short_name) BETWEEN 1 AND 40),
    ad_user_ou           text        NOT NULL DEFAULT '',   -- DN der Schul-OU; alle Konten darunter gehören zum Mandanten
    ad_teacher_group     text,                              -- DN der Lehrkräfte-Gruppe (verschachtelte Gruppen werden aufgelöst)
    ad_teacher_ou        text,                              -- alternativ: DN einer OU, deren Konten Lehrkräfte sind
    loan_days_book       integer     NOT NULL DEFAULT 28 CHECK (loan_days_book       BETWEEN 1 AND 365),
    loan_days_tablet     integer     NOT NULL DEFAULT 7  CHECK (loan_days_tablet     BETWEEN 1 AND 365),
    loan_days_equipment  integer     NOT NULL DEFAULT 14 CHECK (loan_days_equipment  BETWEEN 1 AND 365),
    max_renewals         integer     NOT NULL DEFAULT 2  CHECK (max_renewals         BETWEEN 0 AND 20),
    max_loans_per_user   integer     NOT NULL DEFAULT 10 CHECK (max_loans_per_user   BETWEEN 1 AND 200),
    active               boolean     NOT NULL DEFAULT true,
    created_at           timestamptz NOT NULL DEFAULT now()
);

-- ---------------------------------------------------------------------------
-- Benutzer (Abbild des Active Directory; wird per Anmeldung und Synchronisation gepflegt)
-- ---------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS users (
    sam          text        PRIMARY KEY CHECK (sam = lower(sam)),
    tenant_id    text        REFERENCES tenants(id),
    display_name text        NOT NULL,
    mail         text,
    dn           text,
    is_teacher   boolean     NOT NULL DEFAULT false,
    enabled      boolean     NOT NULL DEFAULT true,
    last_sync    timestamptz,
    last_login   timestamptz,
    search_text  text        GENERATED ALWAYS AS (lower(display_name || ' ' || sam)) STORED
);
CREATE INDEX IF NOT EXISTS users_tenant       ON users (tenant_id) WHERE enabled;
CREATE INDEX IF NOT EXISTS users_search_trgm  ON users USING gin (search_text gin_trgm_ops);

-- ---------------------------------------------------------------------------
-- Medien / Bestand  (Bücher, Tablets, Arbeitsmittel)
-- ---------------------------------------------------------------------------
CREATE SEQUENCE IF NOT EXISTS inventory_no_seq;   -- GLOBALE Inventarnummern-Vergabe, mandantenübergreifend

CREATE TABLE IF NOT EXISTS items (
    inv_no         text        PRIMARY KEY CHECK (inv_no ~ '^[A-Z0-9][A-Z0-9._-]{0,39}$'),
    tenant_id      text        NOT NULL REFERENCES tenants(id),
    item_type      text        NOT NULL CHECK (item_type IN ('book', 'tablet', 'equipment')),
    title          text        NOT NULL CHECK (length(title) BETWEEN 1 AND 300),
    creator        text,                       -- Autor bzw. Hersteller
    isbn           text,
    serial_no      text,                       -- Seriennummer (Tablets, Geräte)
    category       text,
    location       text,
    item_condition text,
    notes          text,
    status         text        NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'defect', 'retired', 'lost')),
    created_at     timestamptz NOT NULL DEFAULT now(),
    created_by     text,
    updated_at     timestamptz NOT NULL DEFAULT now(),
    updated_by     text,
    search_text    text        GENERATED ALWAYS AS (
        lower(inv_no || ' ' || title || ' ' || coalesce(creator, '') || ' ' || coalesce(isbn, '') || ' ' ||
              coalesce(serial_no, '') || ' ' || coalesce(category, ''))
    ) STORED
);
CREATE INDEX IF NOT EXISTS items_tenant_type   ON items (tenant_id, item_type);

-- ---------------------------------------------------------------------------
-- Ausleihen
-- ---------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS loans (
    id             bigserial   PRIMARY KEY,
    inv_no         text        NOT NULL REFERENCES items(inv_no),
    tenant_id      text        NOT NULL REFERENCES tenants(id),
    borrower_sam   text        REFERENCES users(sam),        -- NULL bei Freitext-Entleiher (z. B. "Klasse 7a") oder nach Anonymisierung
    borrower_label text        NOT NULL,                     -- Anzeigename zum Zeitpunkt der Ausleihe
    loan_date      timestamptz NOT NULL DEFAULT now(),
    due_date       date        NOT NULL,
    return_date    timestamptz,
    lent_by        text        NOT NULL,
    returned_by    text,
    renewals       integer     NOT NULL DEFAULT 0,
    notes          text
);
-- Das Medium kann zur selben Zeit nur EINE offene Ausleihe haben – die Datenbank garantiert das.
CREATE UNIQUE INDEX IF NOT EXISTS loans_one_open_per_item ON loans (inv_no) WHERE return_date IS NULL;
CREATE INDEX IF NOT EXISTS loans_borrower      ON loans (borrower_sam, return_date);
CREATE INDEX IF NOT EXISTS loans_tenant_open   ON loans (tenant_id, due_date) WHERE return_date IS NULL;
CREATE INDEX IF NOT EXISTS loans_inv           ON loans (inv_no, loan_date DESC);
CREATE INDEX IF NOT EXISTS loans_returned      ON loans (return_date) WHERE return_date IS NOT NULL;

-- ---------------------------------------------------------------------------
-- Vormerkungen
-- ---------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS reservations (
    id         bigserial   PRIMARY KEY,
    inv_no     text        NOT NULL REFERENCES items(inv_no),
    tenant_id  text        NOT NULL REFERENCES tenants(id),
    user_sam   text        NOT NULL REFERENCES users(sam),
    status     text        NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'fulfilled', 'cancelled')),
    created_at timestamptz NOT NULL DEFAULT now(),
    closed_at  timestamptz
);
CREATE UNIQUE INDEX IF NOT EXISTS reservations_one_open ON reservations (inv_no, user_sam) WHERE status = 'open';
CREATE INDEX IF NOT EXISTS reservations_user    ON reservations (user_sam) WHERE status = 'open';
CREATE INDEX IF NOT EXISTS reservations_tenant  ON reservations (tenant_id, created_at) WHERE status = 'open';

-- ---------------------------------------------------------------------------
-- Protokoll (wer hat wann was getan)
-- ---------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS audit_log (
    id        bigserial   PRIMARY KEY,
    ts        timestamptz NOT NULL DEFAULT now(),
    actor     text        NOT NULL,
    tenant_id text,
    action    text        NOT NULL,
    target    text,
    details   jsonb       NOT NULL DEFAULT '{}'::jsonb
);
CREATE INDEX IF NOT EXISTS audit_ts      ON audit_log (ts DESC);
CREATE INDEX IF NOT EXISTS audit_target  ON audit_log (target);

INSERT INTO schema_version (version) VALUES (1) ON CONFLICT DO NOTHING;

-- ===========================================================================
-- Version 2: Zeitschriften/CDs, Katalogdaten (SRU/Z39.50), Cover-Bilder, Kalender-Buchungen
-- ===========================================================================
CREATE EXTENSION IF NOT EXISTS btree_gist;   -- für die Ausschluss-Bedingung der Buchungen (gleiche Inventarnummer + überlappende Zeit)

-- Bilder (Cover, Fotos). Die Bilder liegen in der Datenbank, werden vom Server geprüft und über /api/images/<id> ausgeliefert.
-- Identische Bilder werden über den SHA-256-Wert nur einmal gespeichert.
CREATE TABLE IF NOT EXISTS images (
    id           bigserial   PRIMARY KEY,
    sha256       text        NOT NULL UNIQUE CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    content_type text        NOT NULL CHECK (content_type IN ('image/jpeg', 'image/png', 'image/webp', 'image/gif')),
    byte_size    integer     NOT NULL CHECK (byte_size BETWEEN 1 AND 3145728),
    data         bytea       NOT NULL,
    source       text        NOT NULL DEFAULT 'upload',          -- upload | openlibrary | googlebooks | musicbrainz | template
    created_at   timestamptz NOT NULL DEFAULT now(),
    created_by   text
);

DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 2) THEN
        -- neue Medientypen
        ALTER TABLE items DROP CONSTRAINT IF EXISTS items_item_type_check;
        ALTER TABLE items ADD CONSTRAINT items_item_type_check CHECK (item_type IN ('book', 'magazine', 'cd', 'tablet', 'equipment'));

        -- Katalogdaten
        ALTER TABLE items ADD COLUMN IF NOT EXISTS issn            text        CHECK (length(issn) <= 20);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS ean             text        CHECK (length(ean) <= 20);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS publisher       text        CHECK (length(publisher) <= 200);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS pub_year        text        CHECK (pub_year ~ '^[0-9]{4}$');
        ALTER TABLE items ADD COLUMN IF NOT EXISTS edition         text        CHECK (length(edition) <= 120);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS series          text        CHECK (length(series) <= 200);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS pages           text        CHECK (length(pages) <= 80);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS language        text        CHECK (length(language) <= 40);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS subjects        text        CHECK (length(subjects) <= 500);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS description     text        CHECK (length(description) <= 4000);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS meta_source     text        CHECK (length(meta_source) <= 60);   -- woher die Katalogdaten stammen (z. B. dnb)
        ALTER TABLE items ADD COLUMN IF NOT EXISTS cover_id        bigint      REFERENCES images(id) ON DELETE SET NULL;
        ALTER TABLE items ADD COLUMN IF NOT EXISTS cover_checked_at timestamptz;                                    -- letzte automatische Cover-Suche
        ALTER TABLE items ADD COLUMN IF NOT EXISTS bookable        boolean     NOT NULL DEFAULT false;               -- im Kalender buchbar

        -- Bestehende Tablets und Arbeitsmittel sind ab jetzt buchbar (Bücher bleiben es nur auf Wunsch)
        UPDATE items SET bookable = true WHERE item_type IN ('tablet', 'equipment');

        -- Suchtext und Werk-Schlüssel (alle Exemplare desselben Werks werden in der "virtuellen Bibliothek" zusammengefasst)
        ALTER TABLE items DROP COLUMN search_text;   -- entfernt auch den zugehörigen Trigramm-Index
        ALTER TABLE items ADD COLUMN search_text text GENERATED ALWAYS AS (
            lower(inv_no || ' ' || title || ' ' || coalesce(creator, '') || ' ' || coalesce(isbn, '') || ' ' ||
                  regexp_replace(coalesce(isbn, ''), '[^0-9Xx]', '', 'g') || ' ' || coalesce(issn, '') || ' ' || coalesce(ean, '') || ' ' ||
                  coalesce(serial_no, '') || ' ' || coalesce(category, '') || ' ' || coalesce(publisher, '') || ' ' ||
                  coalesce(series, '') || ' ' || coalesce(subjects, ''))
        ) STORED;
        ALTER TABLE items ADD COLUMN work_key text GENERATED ALWAYS AS (
            CASE
                WHEN coalesce(isbn, '') <> '' AND regexp_replace(isbn, '[^0-9Xx]', '', 'g') <> '' THEN 'i:' || upper(regexp_replace(isbn, '[^0-9Xx]', '', 'g'))
                WHEN coalesce(ean, '') <> '' AND regexp_replace(ean, '[^0-9]', '', 'g') <> '' THEN 'e:' || regexp_replace(ean, '[^0-9]', '', 'g')
                WHEN item_type = 'magazine' THEN 's:' || upper(regexp_replace(coalesce(issn, ''), '[^0-9Xx]', '', 'g')) || ':' || lower(title)
                ELSE 't:' || item_type || ':' || lower(title) || '|' || lower(coalesce(creator, ''))
            END
        ) STORED;
        CREATE INDEX items_search_trgm ON items USING gin (search_text gin_trgm_ops);
        CREATE INDEX items_work        ON items (tenant_id, work_key);
        CREATE INDEX items_cover       ON items (cover_id) WHERE cover_id IS NOT NULL;
        CREATE INDEX items_cover_todo  ON items (cover_checked_at NULLS FIRST) WHERE cover_id IS NULL AND status = 'active';

        INSERT INTO schema_version (version) VALUES (2);
    END IF;
END
$mig$;

CREATE INDEX IF NOT EXISTS items_created     ON items (tenant_id, created_at DESC);
CREATE INDEX IF NOT EXISTS items_bookable    ON items (tenant_id) WHERE bookable;

-- Kalender-Buchungen (Geräte/Medien für einen Zeitraum an einem Tag, nur Lehrkräfte).
-- Zeiten sind echte Zeitpunkte (timestamptz); die Anwendung rechnet Ein-/Ausgabe als Ortszeit Europe/Berlin.
-- Die Datenbank garantiert: dasselbe Medium kann nicht zweimal zur selben Zeit gebucht werden.
CREATE TABLE IF NOT EXISTS bookings (
    id           bigserial   PRIMARY KEY,
    group_id     uuid        NOT NULL DEFAULT gen_random_uuid(),   -- mehrere Medien in einem Vorgang (z. B. Tablet-Koffer)
    inv_no       text        NOT NULL REFERENCES items(inv_no),
    tenant_id    text        NOT NULL REFERENCES tenants(id),
    user_sam     text        REFERENCES users(sam),
    user_label   text        NOT NULL,
    starts_at    timestamptz NOT NULL,
    ends_at      timestamptz NOT NULL,
    purpose      text        CHECK (length(purpose) <= 200),
    status       text        NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'cancelled')),
    created_at   timestamptz NOT NULL DEFAULT now(),
    created_by   text        NOT NULL,
    cancelled_at timestamptz,
    cancelled_by text,
    cancel_reason text,
    CONSTRAINT bookings_valid_range CHECK (ends_at > starts_at AND ends_at <= starts_at + interval '1 day'),
    CONSTRAINT bookings_no_overlap  EXCLUDE USING gist (inv_no WITH =, tstzrange(starts_at, ends_at) WITH &&) WHERE (status = 'active')
);
CREATE INDEX IF NOT EXISTS bookings_tenant_time ON bookings (tenant_id, starts_at) WHERE status = 'active';
CREATE INDEX IF NOT EXISTS bookings_user        ON bookings (user_sam, starts_at) WHERE status = 'active';
CREATE INDEX IF NOT EXISTS bookings_group       ON bookings (group_id);

-- ===========================================================================
-- Version 3: Inventarnummern-Muster, Kategorien, Gruppen (Sets) und Sammel-Ausleihen
-- ===========================================================================

-- Muster für Inventarnummern je Grundart (global, gilt für alle Schulen), z. B. TA{YY}-{NNNN} -> TA24-0001.
-- Ein leeres Muster bedeutet: fortlaufende Nummer aus inventory_no_seq (Präfix aus der Konfiguration, wie in Version 1/2).
CREATE TABLE IF NOT EXISTS inv_patterns (
    item_type  text        PRIMARY KEY CHECK (item_type IN ('book', 'magazine', 'cd', 'tablet', 'equipment')),
    pattern    text        NOT NULL CHECK (length(pattern) <= 60),
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by text
);

-- Laufende Nummern je Präfix (z. B. "TA24-" -> zuletzt vergeben: 17). Die Vergabe ist atomar und lückenlos,
-- weil der Zähler in derselben Transaktion wie das Anlegen der Medien erhöht wird.
CREATE TABLE IF NOT EXISTS inv_counters (
    prefix text   PRIMARY KEY CHECK (prefix ~ '^[A-Z0-9._-]{1,40}$'),
    last_n bigint NOT NULL DEFAULT 0 CHECK (last_n >= 0)
);

-- Verwaltete Kategorien je Schule. items.category bleibt der gespeicherte Text; diese Tabelle liefert die Auswahlliste
-- und optional eine abweichende Leihfrist für alle Medien der Kategorie.
CREATE TABLE IF NOT EXISTS categories (
    id         bigserial   PRIMARY KEY,
    tenant_id  text        NOT NULL REFERENCES tenants(id),
    name       text        NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    item_type  text        CHECK (item_type IN ('book', 'magazine', 'cd', 'tablet', 'equipment')),   -- NULL = für alle Typen
    loan_days  integer     CHECK (loan_days BETWEEN 1 AND 365),                                      -- NULL = Leihfrist des Typs
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX IF NOT EXISTS categories_name ON categories (tenant_id, lower(name));

-- Gruppen (Sets), z. B. "Tablet-Koffer A" mit 16 Tablets. Eine Gruppe wird in einem Zug an eine Klasse verliehen.
CREATE SEQUENCE IF NOT EXISTS item_group_seq;
CREATE TABLE IF NOT EXISTS item_groups (
    id          bigserial   PRIMARY KEY,
    tenant_id   text        NOT NULL REFERENCES tenants(id),
    code        text        NOT NULL UNIQUE DEFAULT ('GR-' || lpad(nextval('item_group_seq')::text, 4, '0')) CHECK (code ~ '^GR-[0-9]{4,12}$'),
    name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    description text        CHECK (length(description) <= 500),
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  text
);
CREATE UNIQUE INDEX IF NOT EXISTS item_groups_name ON item_groups (tenant_id, lower(name));

ALTER TABLE items ADD COLUMN IF NOT EXISTS acquired_year smallint CHECK (acquired_year BETWEEN 1900 AND 2100);
ALTER TABLE items ADD COLUMN IF NOT EXISTS group_id       bigint   REFERENCES item_groups(id) ON DELETE SET NULL;
CREATE INDEX IF NOT EXISTS items_group    ON items (group_id) WHERE group_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS items_category ON items (tenant_id, lower(category)) WHERE category IS NOT NULL;

-- Sammel-Ausleihe: jede Ausleihe bleibt eine Zeile je Medium; zusammengehörige Zeilen teilen sich batch_id.
ALTER TABLE loans ADD COLUMN IF NOT EXISTS batch_id   uuid;
ALTER TABLE loans ADD COLUMN IF NOT EXISTS group_name text CHECK (length(group_name) <= 120);   -- Name der Gruppe zum Zeitpunkt der Ausleihe
CREATE INDEX IF NOT EXISTS loans_batch ON loans (batch_id) WHERE batch_id IS NOT NULL;

DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 3) THEN
        -- Standard-Muster (nur einmalig; danach pflegt sie der Schulträger in der Anwendung)
        INSERT INTO inv_patterns (item_type, pattern) VALUES
            ('book',      'BU{YY}-{NNNN}'),
            ('magazine',  'ZS{YY}-{NNNN}'),
            ('cd',        'CD{YY}-{NNNN}'),
            ('tablet',    'TA{YY}-{NNNN}'),
            ('equipment', 'AM{YY}-{NNNN}')
        ON CONFLICT DO NOTHING;

        -- Bereits verwendete Kategorien in die Verwaltung übernehmen (je Schule, Groß-/Kleinschreibung zusammengefasst)
        INSERT INTO categories (tenant_id, name)
        SELECT DISTINCT ON (tenant_id, lower(category)) tenant_id, category
        FROM items
        WHERE coalesce(category, '') <> '' AND length(category) <= 80
        ORDER BY tenant_id, lower(category), category
        ON CONFLICT DO NOTHING;

        INSERT INTO schema_version (version) VALUES (3);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 4: Rechtesystem (Bibliotheksadmins je Schule, Rechte für Benutzer/Gruppen) und Reservierung ganzer Gruppen (Sets)
-- ===========================================================================

-- Benutzergruppen je Schule (von Bibliotheksadmins gepflegt), z. B. "Medienbeauftragte" oder "Schülerbibliothek".
CREATE TABLE IF NOT EXISTS perm_groups (
    id          bigserial   PRIMARY KEY,
    tenant_id   text        NOT NULL REFERENCES tenants(id),
    name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    description text        CHECK (length(description) <= 300),
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  text
);
CREATE UNIQUE INDEX IF NOT EXISTS perm_groups_name ON perm_groups (tenant_id, lower(name));

CREATE TABLE IF NOT EXISTS perm_group_members (
    group_id bigint      NOT NULL REFERENCES perm_groups(id) ON DELETE CASCADE,
    sam      text        NOT NULL REFERENCES users(sam) ON DELETE CASCADE,
    added_at timestamptz NOT NULL DEFAULT now(),
    added_by text,
    PRIMARY KEY (group_id, sam)
);
CREATE INDEX IF NOT EXISTS perm_group_members_sam ON perm_group_members (sam);

-- Vergebene Rechte. Ein Eintrag = ein Recht für einen Berechtigten innerhalb EINER Schule.
--   subject_type 'role'    -> subject_key 'teacher' (alle Lehrkräfte der Schule laut AD)
--                'user'    -> subject_key = Anmeldename (sAMAccountName, klein)
--                'group'   -> subject_key = perm_groups.id (Benutzergruppe der Schule)
--                'adgroup' -> subject_key = Distinguished Name einer AD-Gruppe (normalisiert: klein, ohne Leerzeichen nach Komma)
--   permission 'library.admin' = Bibliotheksadmin der Schule (nur der Schulträger vergibt es); er hat alle Rechte der Schule.
CREATE TABLE IF NOT EXISTS perm_grants (
    id           bigserial   PRIMARY KEY,
    tenant_id    text        NOT NULL REFERENCES tenants(id),
    subject_type text        NOT NULL CHECK (subject_type IN ('role', 'user', 'group', 'adgroup')),
    subject_key  text        NOT NULL CHECK (length(subject_key) BETWEEN 1 AND 500),
    permission   text        NOT NULL CHECK (permission ~ '^[a-z]+([.][a-z]+)+$'),
    granted_by   text,
    granted_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, subject_type, subject_key, permission)
);
CREATE INDEX IF NOT EXISTS perm_grants_subject ON perm_grants (tenant_id, subject_type, subject_key);

-- Mitgliedschaften in AD-Gruppen (nur Gruppen, die für Rechte benutzt werden; wird bei der Anmeldung aktualisiert)
ALTER TABLE users ADD COLUMN IF NOT EXISTS ad_groups text[] NOT NULL DEFAULT '{}';

-- Gruppen (Sets) im Kalender: Reservierung ganzer Sets
ALTER TABLE item_groups ADD COLUMN IF NOT EXISTS bookable boolean NOT NULL DEFAULT true;
ALTER TABLE bookings ADD COLUMN IF NOT EXISTS item_group_id   bigint REFERENCES item_groups(id) ON DELETE SET NULL;
ALTER TABLE bookings ADD COLUMN IF NOT EXISTS item_group_name text   CHECK (length(item_group_name) <= 120);   -- Name des Sets zum Zeitpunkt der Reservierung
CREATE INDEX IF NOT EXISTS bookings_item_group ON bookings (item_group_id) WHERE item_group_id IS NOT NULL;

DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 4) THEN
        -- Bisheriges Verhalten bleibt erhalten: alle Lehrkräfte einer Schule dürfen weiterhin alles außer Rechte verwalten und fremde
        -- Reservierungen stornieren. Die Bibliotheksadmins der Schule können das anschließend einschränken.
        INSERT INTO perm_grants (tenant_id, subject_type, subject_key, permission, granted_by)
        SELECT t.id, 'role', 'teacher', p.permission, 'migration'
        FROM tenants t
        CROSS JOIN (VALUES ('items.view'), ('items.edit'), ('categories.manage'), ('groups.manage'), ('loans.manage'), ('bookings.create')) AS p(permission)
        ON CONFLICT DO NOTHING;

        INSERT INTO schema_version (version) VALUES (4);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 5: weitere Nummernkreise, E-Mail-Benachrichtigungen, Benutzerverwaltung (Mail-Zuordnung, entfallene AD-Konten), Statistik
-- ===========================================================================

-- Weitere Nummernkreise neben dem Muster je Grundart (inv_patterns). Ein Nummernkreis gilt für eine Grundart und kann an eine
-- Kategorie gebunden sein (z. B. Tablets der Kategorie "Notebooks" -> NB{YY}-{NNNN}); er lässt sich beim Anlegen auch ausdrücklich wählen.
-- Die laufenden Nummern zählt weiterhin inv_counters je Präfix, damit sich Nummern nie doppeln, auch wenn zwei Kreise dasselbe Präfix hätten.
CREATE TABLE IF NOT EXISTS inv_series (
    id         bigserial   PRIMARY KEY,
    name       text        NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    item_type  text        NOT NULL CHECK (item_type IN ('book', 'magazine', 'cd', 'tablet', 'equipment')),
    category   text        CHECK (category IS NULL OR length(category) BETWEEN 1 AND 80),
    pattern    text        NOT NULL CHECK (length(pattern) BETWEEN 1 AND 60),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by text,
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by text
);
CREATE UNIQUE INDEX IF NOT EXISTS inv_series_name ON inv_series (lower(name));
CREATE UNIQUE INDEX IF NOT EXISTS inv_series_category ON inv_series (item_type, lower(category)) WHERE category IS NOT NULL;

-- Benutzerverwaltung: eigene Mail-Adresse (überschreibt die aus dem AD), Mails unterdrücken, Zeitpunkt, seit dem das Konto im AD fehlt
ALTER TABLE users ADD COLUMN IF NOT EXISTS mail_override text    CHECK (length(mail_override) <= 254);
ALTER TABLE users ADD COLUMN IF NOT EXISTS mail_optout   boolean NOT NULL DEFAULT false;
ALTER TABLE users ADD COLUMN IF NOT EXISTS missing_since timestamptz;
CREATE INDEX IF NOT EXISTS users_missing ON users (tenant_id, missing_since) WHERE missing_since IS NOT NULL;

-- Merker, damit Erinnerungen je Ausleihe nicht doppelt verschickt werden
ALTER TABLE loans ADD COLUMN IF NOT EXISTS due_notified_on     date;
ALTER TABLE loans ADD COLUMN IF NOT EXISTS overdue_notified_on date;
CREATE INDEX IF NOT EXISTS loans_tenant_loan_date ON loans (tenant_id, loan_date);

-- Welche Ereignisse lösen in einer Schule Mails aus, und an wen? (von den Bibliotheksadmins der Schule gepflegt)
--   enabled        Ereignis eingeschaltet (ohne Eintrag: aus)
--   notify_person  die betroffene Person (z. B. Entleiher) bekommt die Mail
--   recipients     weitere Empfänger: [{"type":"user","key":"sam"},{"type":"group","key":"12"},{"type":"address","key":"a@b.de"}]
--   params         Einstellungen des Ereignisses (z. B. {"days":3} bzw. {"repeatDays":7})
CREATE TABLE IF NOT EXISTS mail_settings (
    tenant_id     text        NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    event         text        NOT NULL CHECK (event ~ '^[a-z]+([.][a-z_]+)+$'),
    enabled       boolean     NOT NULL DEFAULT false,
    notify_person boolean     NOT NULL DEFAULT true,
    recipients    jsonb       NOT NULL DEFAULT '[]'::jsonb,
    params        jsonb       NOT NULL DEFAULT '{}'::jsonb,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    updated_by    text,
    PRIMARY KEY (tenant_id, event)
);

-- Warteschlange der ausgehenden Mails. Die Mails werden in derselben Transaktion wie das Ereignis eingetragen und danach
-- vom Hintergrundlauf verschickt (mit Wiederholung bei Fehlern).
CREATE TABLE IF NOT EXISTS mail_outbox (
    id           bigserial   PRIMARY KEY,
    tenant_id    text        REFERENCES tenants(id) ON DELETE SET NULL,
    event        text        NOT NULL,
    to_addr      text        NOT NULL CHECK (length(to_addr) <= 254),
    to_name      text,
    to_sam       text,
    subject      text        NOT NULL,
    body         text        NOT NULL,
    status       text        NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sending', 'sent', 'failed', 'cancelled')),
    attempts     integer     NOT NULL DEFAULT 0,
    next_attempt timestamptz NOT NULL DEFAULT now(),
    locked_at    timestamptz,
    last_error   text,
    dedupe_key   text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    sent_at      timestamptz
);
CREATE INDEX IF NOT EXISTS mail_outbox_due     ON mail_outbox (next_attempt) WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS mail_outbox_tenant  ON mail_outbox (tenant_id, created_at DESC);
CREATE INDEX IF NOT EXISTS mail_outbox_sam     ON mail_outbox (to_sam) WHERE to_sam IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS mail_outbox_dedupe ON mail_outbox (tenant_id, dedupe_key) WHERE dedupe_key IS NOT NULL;

DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 5) THEN
        -- Statistiken (ohne Personenbezug) dürfen alle Lehrkräfte ansehen, wie bisher die Übersicht; Bibliotheksadmins können das ändern.
        INSERT INTO perm_grants (tenant_id, subject_type, subject_key, permission, granted_by)
        SELECT t.id, 'role', 'teacher', 'reports.view', 'migration' FROM tenants t
        ON CONFLICT DO NOTHING;

        INSERT INTO schema_version (version) VALUES (5);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 6: Schulträger-Administratoren aus dem Active Directory
-- ===========================================================================

-- Wer außer den Angaben der Konfiguration (Auth.Ad.AdminGroupDn / AdminUsers) Schulträger-Administrator ist.
-- Die Schulträger-Administration pflegt die Liste in der Oberfläche (Menüpunkt "Administratoren").
--   subject_type  'user' = einzelnes AD-Konto, 'adgroup' = AD-Sicherheitsgruppe (verschachtelte Gruppen zählen mit)
--   subject_key   user: Anmeldename (klein) | adgroup: Distinguished Name (normalisiert: klein, ohne Leerzeichen um Kommas)
--   label/detail  Anzeigename und Originalschreibweise zum Zeitpunkt des Hinzufügens (nur zur Anzeige)
CREATE TABLE IF NOT EXISTS admin_grants (
    id           bigserial   PRIMARY KEY,
    subject_type text        NOT NULL CHECK (subject_type IN ('user', 'adgroup')),
    subject_key  text        NOT NULL CHECK (length(subject_key) BETWEEN 1 AND 500),
    label        text        NOT NULL DEFAULT '' CHECK (length(label) <= 200),
    detail       text        NOT NULL DEFAULT '' CHECK (length(detail) <= 500),
    added_by     text        NOT NULL,
    added_at     timestamptz NOT NULL DEFAULT now(),
    UNIQUE (subject_type, subject_key)
);

DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 6) THEN
        INSERT INTO schema_version (version) VALUES (6);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 7: Schadenmatrix, Zwischenspeicher für Katalogdaten
-- ===========================================================================

-- Mögliche Schäden einer Schule (von den Bibliotheksadmins gepflegt) und die Grundarten, für die sie gelten (die "Matrix").
--   item_types  Grundarten, bei denen die Schadenart zur Auswahl steht
--   blocks_use  der Schaden macht das Medium unbrauchbar: der Status wechselt auf "defekt" (nicht ausleihbar, Reservierungen entfallen)
--   active      false = nicht mehr zur Auswahl; bereits erfasste Schäden bleiben sichtbar
CREATE TABLE IF NOT EXISTS damage_types (
    id         bigserial   PRIMARY KEY,
    tenant_id  text        NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    label      text        NOT NULL CHECK (length(label) BETWEEN 1 AND 80),
    item_types text[]      NOT NULL CHECK (cardinality(item_types) >= 1 AND item_types <@ ARRAY['book', 'magazine', 'cd', 'tablet', 'equipment']::text[]),
    blocks_use boolean     NOT NULL DEFAULT false,
    active     boolean     NOT NULL DEFAULT true,
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by text,
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by text
);
CREATE UNIQUE INDEX IF NOT EXISTS damage_types_label ON damage_types (tenant_id, lower(label));

-- Schäden an einem Exemplar. Ein Schaden bleibt als Verlauf erhalten, auch wenn er behoben wurde (resolved_at gesetzt).
--   label/blocks_use  Abzug der Schadenart zum Zeitpunkt der Erfassung (bleibt lesbar, auch wenn die Schadenart später gelöscht wird)
--   source            'item' = am Exemplar erfasst, 'return' = bei der Rückgabe
CREATE TABLE IF NOT EXISTS item_damages (
    id             bigserial   PRIMARY KEY,
    inv_no         text        NOT NULL REFERENCES items(inv_no) ON DELETE CASCADE ON UPDATE CASCADE,
    damage_type_id bigint      REFERENCES damage_types(id) ON DELETE SET NULL,
    label          text        NOT NULL CHECK (length(label) BETWEEN 1 AND 80),
    blocks_use     boolean     NOT NULL DEFAULT false,
    source         text        NOT NULL DEFAULT 'item' CHECK (source IN ('item', 'return')),
    reported_at    timestamptz NOT NULL DEFAULT now(),
    reported_by    text,
    resolved_at    timestamptz,
    resolved_by    text
);
CREATE INDEX IF NOT EXISTS item_damages_open ON item_damages (inv_no) WHERE resolved_at IS NULL;
CREATE UNIQUE INDEX IF NOT EXISTS item_damages_open_type ON item_damages (inv_no, damage_type_id) WHERE resolved_at IS NULL AND damage_type_id IS NOT NULL;

-- Zwischenspeicher für Katalogdaten: einmal abgerufene oder erfasste Daten müssen bei der nächsten Aufnahme nicht neu eingegeben werden.
--   origin 'remote'  aus einem Katalog abgerufen: gilt für alle Schulen, läuft nach der eingestellten Frist ab
--   origin 'manual'  beim Speichern eines Mediums übernommen: gilt nur für die eigene Schule, läuft nicht ab
--   cache_keys       normalisierte Kennungen ('isbn:9783…' = ISBN-13, 'issn:…', 'ean:…'); ein Satz kann mehrere haben
--   record           der Katalogsatz (Felder wie in der Katalogsuche; bei 'manual' auch coverId)
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 7) THEN
        CREATE TABLE IF NOT EXISTS meta_cache (
            id           bigserial   PRIMARY KEY,
            origin       text        NOT NULL CHECK (origin IN ('remote', 'manual')),
            tenant_id    text        REFERENCES tenants(id) ON DELETE CASCADE,
            cache_keys   text[]      NOT NULL DEFAULT '{}'::text[],
            item_type    text,
            title        text        NOT NULL,
            search_text  text        NOT NULL DEFAULT '',
            record       jsonb       NOT NULL,
            source       text,
            hits         integer     NOT NULL DEFAULT 0,
            fetched_at   timestamptz NOT NULL DEFAULT now(),
            last_used_at timestamptz,
            updated_by   text,
            CHECK ((origin = 'manual') = (tenant_id IS NOT NULL))
        );
        CREATE INDEX IF NOT EXISTS meta_cache_keys   ON meta_cache USING gin (cache_keys);
        CREATE INDEX IF NOT EXISTS meta_cache_origin ON meta_cache (origin, fetched_at);
        CREATE INDEX IF NOT EXISTS meta_cache_tenant ON meta_cache (tenant_id) WHERE tenant_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS meta_cache_search_trgm ON meta_cache USING gin (search_text gin_trgm_ops);

        INSERT INTO schema_version (version) VALUES (7);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 8: Katalogdaten werden nur einmal gespeichert (meta_records) und von den Exemplaren (items) verknüpft;
--            Änderungen an gemeinsamen Katalogdaten brauchen die Bestätigung anderer Schulen (meta_changes);
--            einheitliche Bildgröße (images.normalized)
-- ===========================================================================
-- Ein Katalogsatz (meta_records) beschreibt ein Werk: Titel, Autor, ISBN/ISSN/EAN, Verlag, Beschreibung, Cover usw.
-- Jedes Exemplar (items) verweist mit meta_id auf genau einen Katalogsatz und behält nur, was zum einzelnen Stück gehört
-- (Inventarnummer, Seriennummer, Standort, Zustand, Status, Notizen ...).
--   tenant_id IS NULL   gemeinsamer Satz: Bücher, Zeitschriften und CDs mit Kennung (ISBN/EAN/ISSN); alle Schulen nutzen denselben Satz
--   tenant_id = <Schule> schulinterner Satz: Tablets, Arbeitsmittel und Medien ohne Kennung; nur Exemplare dieser Schule verweisen darauf
-- Ein gemeinsamer Satz ohne Exemplar ist ein Zwischenspeicher-Eintrag (aus einem Katalog abgerufen, noch nicht aufgenommen).

-- Prüfziffern und normalisierte Kennungen (müssen mit lib/Meta.ps1 / lib/MetaCache.ps1 übereinstimmen)
CREATE OR REPLACE FUNCTION bib_ean13_ok(d text) RETURNS boolean LANGUAGE plpgsql IMMUTABLE AS $f$
DECLARE
    s integer := 0;
    i integer;
BEGIN
    IF d IS NULL OR d !~ '^[0-9]{13}$' THEN RETURN false; END IF;
    FOR i IN 1..12 LOOP
        s := s + substr(d, i, 1)::integer * CASE WHEN i % 2 = 0 THEN 3 ELSE 1 END;
    END LOOP;
    RETURN (10 - s % 10) % 10 = substr(d, 13, 1)::integer;
END
$f$;

CREATE OR REPLACE FUNCTION bib_isbn13_ok(d text) RETURNS boolean LANGUAGE sql IMMUTABLE AS $f$
    SELECT d ~ '^97[89][0-9]{10}$' AND bib_ean13_ok(d)
$f$;

CREATE OR REPLACE FUNCTION bib_isbn10_ok(d text) RETURNS boolean LANGUAGE plpgsql IMMUTABLE AS $f$
DECLARE
    s integer := 0;
    i integer;
BEGIN
    IF d IS NULL OR d !~ '^[0-9]{9}[0-9X]$' THEN RETURN false; END IF;
    FOR i IN 1..10 LOOP
        s := s + (CASE WHEN substr(d, i, 1) = 'X' THEN 10 ELSE substr(d, i, 1)::integer END) * (11 - i);
    END LOOP;
    RETURN s % 11 = 0;
END
$f$;

CREATE OR REPLACE FUNCTION bib_isbn10_to_13(d text) RETURNS text LANGUAGE plpgsql IMMUTABLE AS $f$
DECLARE
    b text;
    s integer := 0;
    i integer;
BEGIN
    IF NOT bib_isbn10_ok(d) THEN RETURN ''; END IF;
    b := '978' || substr(d, 1, 9);
    FOR i IN 1..12 LOOP
        s := s + substr(b, i, 1)::integer * CASE WHEN i % 2 = 0 THEN 3 ELSE 1 END;
    END LOOP;
    RETURN b || ((10 - s % 10) % 10)::text;
END
$f$;

CREATE OR REPLACE FUNCTION bib_issn_norm(v text) RETURNS text LANGUAGE plpgsql IMMUTABLE AS $f$
DECLARE
    d text := upper(regexp_replace(coalesce(v, ''), '[^0-9Xx]', '', 'g'));
    s integer := 0;
    i integer;
    chk integer;
    cc text;
BEGIN
    IF d !~ '^[0-9]{7}[0-9X]$' THEN RETURN ''; END IF;
    FOR i IN 1..7 LOOP
        s := s + substr(d, i, 1)::integer * (9 - i);
    END LOOP;
    chk := (11 - s % 11) % 11;
    cc := CASE WHEN chk = 10 THEN 'X' ELSE chk::text END;
    IF cc <> substr(d, 8, 1) THEN RETURN ''; END IF;
    RETURN substr(d, 1, 4) || '-' || substr(d, 5);
END
$f$;

-- ISBN immer als ISBN-13 ('isbn:978…'), EAN als Ziffern ('ean:…'), ISSN mit Bindestrich ('issn:1234-5678').
-- Eine EAN, die eine ISBN-13 ist, zählt auch als ISBN. Ungültige Prüfziffern ergeben keinen Schlüssel.
CREATE OR REPLACE FUNCTION bib_meta_keys(p_isbn text, p_ean text, p_issn text) RETURNS text[] LANGUAGE plpgsql IMMUTABLE AS $f$
DECLARE
    k text[] := '{}'::text[];
    d text := upper(regexp_replace(coalesce(p_isbn, ''), '[^0-9Xx]', '', 'g'));
    i13 text := '';
    e text := regexp_replace(coalesce(p_ean, ''), '[^0-9]', '', 'g');
    s text;
BEGIN
    IF length(d) = 10 THEN
        i13 := bib_isbn10_to_13(d);
    ELSIF bib_isbn13_ok(d) THEN
        i13 := d;
    END IF;
    IF i13 <> '' THEN k := k || ('isbn:' || i13); END IF;
    IF e ~ '^[0-9]{8,14}$' THEN
        k := k || ('ean:' || e);
        IF bib_isbn13_ok(e) AND NOT (('isbn:' || e) = ANY (k)) THEN k := k || ('isbn:' || e); END IF;
    END IF;
    s := bib_issn_norm(p_issn);
    IF s <> '' THEN k := k || ('issn:' || s); END IF;
    RETURN k;
END
$f$;

-- Eindeutige Kennung eines Katalogsatzes: ISBN vor EAN vor ISSN; bei Zeitschriften mit nur einer ISSN gehört der Titel dazu
-- (die ISSN gilt für die ganze Reihe, jedes Heft hat einen eigenen Titel). NULL = keine Kennung.
CREATE OR REPLACE FUNCTION bib_meta_ident(p_type text, p_isbn text, p_ean text, p_issn text, p_title text) RETURNS text LANGUAGE plpgsql IMMUTABLE AS $f$
DECLARE
    k text[] := bib_meta_keys(p_isbn, p_ean, p_issn);
    x text;
BEGIN
    FOREACH x IN ARRAY k LOOP
        IF x LIKE 'isbn:%' THEN RETURN x; END IF;
    END LOOP;
    FOREACH x IN ARRAY k LOOP
        IF x LIKE 'ean:%' THEN RETURN x; END IF;
    END LOOP;
    FOREACH x IN ARRAY k LOOP
        IF x LIKE 'issn:%' THEN
            IF p_type = 'magazine' THEN RETURN x || '|' || lower(coalesce(p_title, '')); END IF;
            RETURN x;
        END IF;
    END LOOP;
    RETURN NULL;
END
$f$;

-- Prüfsumme der Katalogfelder (ohne Herkunft und Cover): gleiche Felder = gleicher schulinterner Satz
CREATE OR REPLACE FUNCTION bib_meta_sig(p_type text, p_title text, p_creator text, p_isbn text, p_issn text, p_ean text, p_publisher text,
                                        p_pub_year text, p_edition text, p_series text, p_pages text, p_language text, p_subjects text,
                                        p_description text) RETURNS text LANGUAGE sql IMMUTABLE AS $f$
    SELECT md5(concat_ws(chr(1), p_type, coalesce(p_title, ''), coalesce(p_creator, ''), coalesce(p_isbn, ''), coalesce(p_issn, ''), coalesce(p_ean, ''),
                         coalesce(p_publisher, ''), coalesce(p_pub_year, ''), coalesce(p_edition, ''), coalesce(p_series, ''), coalesce(p_pages, ''),
                         coalesce(p_language, ''), coalesce(p_subjects, ''), coalesce(p_description, '')))
$f$;

CREATE TABLE IF NOT EXISTS meta_records (
    id               bigserial   PRIMARY KEY,
    tenant_id        text        REFERENCES tenants(id) ON DELETE CASCADE,   -- NULL = gemeinsam, sonst nur diese Schule
    item_type        text        NOT NULL CHECK (item_type IN ('book', 'magazine', 'cd', 'tablet', 'equipment')),
    title            text        NOT NULL CHECK (length(title) BETWEEN 1 AND 300),
    creator          text,
    isbn             text,
    issn             text        CHECK (length(issn) <= 20),
    ean              text        CHECK (length(ean) <= 20),
    publisher        text        CHECK (length(publisher) <= 200),
    pub_year         text        CHECK (pub_year ~ '^[0-9]{4}$'),
    edition          text        CHECK (length(edition) <= 120),
    series           text        CHECK (length(series) <= 200),
    pages            text        CHECK (length(pages) <= 80),
    language         text        CHECK (length(language) <= 40),
    subjects         text        CHECK (length(subjects) <= 500),
    description      text        CHECK (length(description) <= 4000),
    meta_source      text        CHECK (length(meta_source) <= 60),          -- woher die Daten stammen (z. B. dnb, manual)
    cover_id         bigint      REFERENCES images(id) ON DELETE SET NULL,
    cover_checked_at timestamptz,                                           -- letzte automatische Cover-Suche
    cache_keys       text[]      GENERATED ALWAYS AS (bib_meta_keys(isbn, ean, issn)) STORED,
    ident            text        GENERATED ALWAYS AS (bib_meta_ident(item_type, isbn, ean, issn, title)) STORED,
    sig              text        GENERATED ALWAYS AS (bib_meta_sig(item_type, title, creator, isbn, issn, ean, publisher, pub_year, edition, series, pages, language, subjects, description)) STORED,
    search_text      text        GENERATED ALWAYS AS (
        lower(title || ' ' || coalesce(creator, '') || ' ' || coalesce(isbn, '') || ' ' || regexp_replace(coalesce(isbn, ''), '[^0-9Xx]', '', 'g') || ' ' ||
              coalesce(issn, '') || ' ' || coalesce(ean, '') || ' ' || coalesce(publisher, '') || ' ' || coalesce(series, '') || ' ' || coalesce(subjects, ''))
    ) STORED,
    -- alle Exemplare desselben Werks werden in der "virtuellen Bibliothek" zusammengefasst
    work_key         text        GENERATED ALWAYS AS (
        CASE WHEN bib_meta_ident(item_type, isbn, ean, issn, title) IS NOT NULL
             THEN 'k:' || item_type || ':' || bib_meta_ident(item_type, isbn, ean, issn, title)
             ELSE 't:' || item_type || ':' || lower(title) || '|' || lower(coalesce(creator, ''))
        END
    ) STORED,
    version          integer     NOT NULL DEFAULT 1,                        -- zählt bestätigte Änderungen
    hits             integer     NOT NULL DEFAULT 0,                        -- wie oft als Zwischenspeicher-Treffer verwendet
    fetched_at       timestamptz NOT NULL DEFAULT now(),                    -- Stand der Daten (Abruf bzw. Erfassung)
    last_used_at     timestamptz,
    created_at       timestamptz NOT NULL DEFAULT now(),
    created_by       text,
    updated_at       timestamptz NOT NULL DEFAULT now(),
    updated_by       text
);
CREATE INDEX IF NOT EXISTS meta_records_keys       ON meta_records USING gin (cache_keys);
CREATE INDEX IF NOT EXISTS meta_records_search     ON meta_records USING gin (search_text gin_trgm_ops);
CREATE INDEX IF NOT EXISTS meta_records_work       ON meta_records (work_key);
CREATE INDEX IF NOT EXISTS meta_records_sig        ON meta_records (tenant_id, item_type, sig) WHERE tenant_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS meta_records_tenant     ON meta_records (tenant_id) WHERE tenant_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS meta_records_cover      ON meta_records (cover_id) WHERE cover_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS meta_records_cover_todo ON meta_records (cover_checked_at NULLS FIRST) WHERE cover_id IS NULL;
CREATE INDEX IF NOT EXISTS meta_records_shared_age ON meta_records (fetched_at) WHERE tenant_id IS NULL;

-- Schlagwörter als Liste (ab Version 16): Stöbern filtert nach Themen und zeigt sie als Regale. Das Feld subjects bleibt der gespeicherte Text
-- („Tiere; Freundschaft; Abenteuer“ aus Katalogdaten bzw. „Tiere, Pferde“ von Hand); getrennt wird an „;“ (falls vorhanden), sonst an „,“.
-- bib_subject_labels liefert die Schlagwörter in Originalschreibweise (ohne Dubletten), bib_subject_keys dieselben in Kleinbuchstaben (Filter, Index).
CREATE OR REPLACE FUNCTION bib_subject_labels(p_subjects text) RETURNS text[] LANGUAGE sql IMMUTABLE AS $f$
    SELECT coalesce(array_agg(b.l ORDER BY b.o), '{}'::text[])
    FROM (
        SELECT DISTINCT ON (lower(a.l)) a.l, a.o
        FROM (
            SELECT btrim(regexp_replace(t.s, '\s+', ' ', 'g'), ' .;,/-') AS l, t.o
            FROM regexp_split_to_table(coalesce(p_subjects, ''),
                                       CASE WHEN strpos(coalesce(p_subjects, ''), ';') > 0 THEN '\s*;\s*' ELSE '\s*,\s*' END) WITH ORDINALITY AS t(s, o)
        ) a
        -- Ohne Codes aus Verlags- und Normdaten, z. B. „(Produktform)Paperback / softback“, „(VLB-WN)1651: …“, „(DE-588)4009816-3“, und reine Zahlen
        WHERE length(a.l) BETWEEN 2 AND 80 AND a.l !~ '^\(' AND a.l !~ '^[0-9 .:/-]+$'
        ORDER BY lower(a.l), a.o
    ) b
$f$;
CREATE OR REPLACE FUNCTION bib_subject_keys(p_subjects text) RETURNS text[] LANGUAGE sql IMMUTABLE AS $f$
    SELECT coalesce(array_agg(lower(x.l) ORDER BY x.o), '{}'::text[]) FROM unnest(bib_subject_labels(p_subjects)) WITH ORDINALITY AS x(l, o)
$f$;
ALTER TABLE meta_records ADD COLUMN IF NOT EXISTS subject_keys text[] GENERATED ALWAYS AS (bib_subject_keys(subjects)) STORED;
CREATE INDEX IF NOT EXISTS meta_records_subjects ON meta_records USING gin (subject_keys);

-- Vorschläge zur Änderung gemeinsamer Katalogdaten. Solange ein Vorschlag offen ist, gelten die bisherigen Werte.
-- Bestätigen darf ein Bibliotheksadmin einer ANDEREN Schule, die selbst Exemplare dieses Satzes hat (oder ein Schulträger-Admin).
CREATE TABLE IF NOT EXISTS meta_changes (
    id            bigserial   PRIMARY KEY,
    record_id     bigint      NOT NULL REFERENCES meta_records(id) ON DELETE CASCADE,
    tenant_id     text        NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,   -- Schule des Vorschlagenden
    inv_no        text,                                                           -- Exemplar, bei dem die Änderung erfasst wurde (nur zur Anzeige)
    proposed_by   text        NOT NULL,
    proposed_name text,
    proposed_at   timestamptz NOT NULL DEFAULT now(),
    changes       jsonb       NOT NULL,                                           -- { "feld": { "old": ..., "new": ... } }
    base_version  integer     NOT NULL,
    status        text        NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected', 'withdrawn', 'superseded', 'expired')),
    decided_by    text,
    decided_name  text,
    decided_tenant text,
    decided_at    timestamptz,
    decision_note text        CHECK (length(decision_note) <= 500)
);
-- (Der Index "höchstens ein offener Vorschlag je Satz und Schule" steht seit Version 15 weiter unten: meta_changes_one_pending_edit / _sync.)
CREATE INDEX IF NOT EXISTS meta_changes_pending ON meta_changes (proposed_at) WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS meta_changes_tenant  ON meta_changes (tenant_id, proposed_at DESC);

-- Einheitliche Bildgröße: normalized = das Bild hat die Standardgröße (Breite × Höhe laut Einstellung)
ALTER TABLE images ADD COLUMN IF NOT EXISTS normalized boolean NOT NULL DEFAULT false;

DO $mig$
DECLARE
    n_items      integer;
    n_global     integer;
    n_private    integer;
    n_cache      integer;
    n_conflicts  integer;
    conflict_list jsonb;
    n_missing    integer;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 8) THEN
        ALTER TABLE items ADD COLUMN IF NOT EXISTS meta_id bigint REFERENCES meta_records(id);

        DROP TABLE IF EXISTS _m8;
        CREATE TEMP TABLE _m8 ON COMMIT DROP AS
        SELECT i.inv_no, i.tenant_id, i.item_type, i.title, i.creator, i.isbn, i.issn, i.ean, i.publisher, i.pub_year, i.edition, i.series, i.pages,
               i.language, i.subjects, i.description, i.meta_source, i.cover_id, i.cover_checked_at, i.updated_at,
               bib_meta_ident(i.item_type, i.isbn, i.ean, i.issn, i.title) AS ident,
               bib_meta_sig(i.item_type, i.title, i.creator, i.isbn, i.issn, i.ean, i.publisher, i.pub_year, i.edition, i.series, i.pages, i.language, i.subjects, i.description) AS sig,
               (CASE WHEN coalesce(i.creator, '')     <> '' THEN 1 ELSE 0 END + CASE WHEN coalesce(i.publisher, '')   <> '' THEN 1 ELSE 0 END +
                CASE WHEN coalesce(i.pub_year, '')    <> '' THEN 1 ELSE 0 END + CASE WHEN coalesce(i.edition, '')     <> '' THEN 1 ELSE 0 END +
                CASE WHEN coalesce(i.series, '')      <> '' THEN 1 ELSE 0 END + CASE WHEN coalesce(i.pages, '')       <> '' THEN 1 ELSE 0 END +
                CASE WHEN coalesce(i.language, '')    <> '' THEN 1 ELSE 0 END + CASE WHEN coalesce(i.subjects, '')    <> '' THEN 1 ELSE 0 END +
                CASE WHEN coalesce(i.description, '') <> '' THEN 2 ELSE 0 END + CASE WHEN i.cover_id IS NOT NULL THEN 2 ELSE 0 END) AS score
        FROM items i;
        SELECT count(*) INTO n_items FROM _m8;

        -- gemeinsame Sätze: Bücher/Zeitschriften/CDs mit Kennung, ein Satz je Kennung. Der vollständigste und jüngste Eintrag bestimmt die Werte,
        -- leere Felder werden aus den übrigen Exemplaren ergänzt.
        INSERT INTO meta_records (tenant_id, item_type, title, creator, isbn, issn, ean, publisher, pub_year, edition, series, pages, language, subjects,
                                  description, meta_source, cover_id, cover_checked_at, fetched_at, created_by, updated_by)
        SELECT NULL, g.item_type,
               (array_agg(g.title ORDER BY g.score DESC, g.updated_at DESC, g.inv_no))[1],
               (array_agg(g.creator     ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.creator, '')     <> ''))[1],
               (array_agg(g.isbn        ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.isbn, '')        <> ''))[1],
               (array_agg(g.issn        ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.issn, '')        <> ''))[1],
               (array_agg(g.ean         ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.ean, '')         <> ''))[1],
               (array_agg(g.publisher   ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.publisher, '')   <> ''))[1],
               (array_agg(g.pub_year    ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.pub_year, '')    <> ''))[1],
               (array_agg(g.edition     ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.edition, '')     <> ''))[1],
               (array_agg(g.series      ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.series, '')      <> ''))[1],
               (array_agg(g.pages       ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.pages, '')       <> ''))[1],
               (array_agg(g.language    ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.language, '')    <> ''))[1],
               (array_agg(g.subjects    ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.subjects, '')    <> ''))[1],
               (array_agg(g.description ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.description, '') <> ''))[1],
               (array_agg(g.meta_source ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE coalesce(g.meta_source, '') <> ''))[1],
               (array_agg(g.cover_id    ORDER BY g.score DESC, g.updated_at DESC, g.inv_no) FILTER (WHERE g.cover_id IS NOT NULL))[1],
               max(g.cover_checked_at),
               max(g.updated_at), 'migration', 'migration'
        FROM _m8 g
        WHERE g.item_type IN ('book', 'magazine', 'cd') AND g.ident IS NOT NULL
        GROUP BY g.item_type, g.ident;
        GET DIAGNOSTICS n_global = ROW_COUNT;

        -- Exemplare mit derselben Kennung, aber abweichendem Titel: der Titel des Satzes gilt künftig für alle; die bisherigen Titel stehen im Protokoll
        SELECT count(*), coalesce(jsonb_agg(jsonb_build_object('ident', c.ident, 'titles', c.titles, 'invNos', c.invs) ORDER BY c.ident) FILTER (WHERE c.rn <= 200), '[]'::jsonb)
        INTO n_conflicts, conflict_list
        FROM (
            SELECT g.ident, (array_agg(DISTINCT g.title))[1:10] AS titles, (array_agg(g.inv_no ORDER BY g.inv_no))[1:20] AS invs,
                   row_number() OVER (ORDER BY g.ident) AS rn
            FROM _m8 g
            WHERE g.item_type IN ('book', 'magazine', 'cd') AND g.ident IS NOT NULL
            GROUP BY g.item_type, g.ident HAVING count(DISTINCT lower(g.title)) > 1
        ) c;

        -- schulinterne Sätze: alle übrigen Exemplare; Exemplare einer Schule mit denselben Katalogfeldern teilen sich einen Satz
        INSERT INTO meta_records (tenant_id, item_type, title, creator, isbn, issn, ean, publisher, pub_year, edition, series, pages, language, subjects,
                                  description, meta_source, cover_id, cover_checked_at, fetched_at, created_by, updated_by)
        SELECT g.tenant_id, g.item_type,
               (array_agg(g.title))[1], (array_agg(g.creator))[1], (array_agg(g.isbn))[1], (array_agg(g.issn))[1], (array_agg(g.ean))[1],
               (array_agg(g.publisher))[1], (array_agg(g.pub_year))[1], (array_agg(g.edition))[1], (array_agg(g.series))[1], (array_agg(g.pages))[1],
               (array_agg(g.language))[1], (array_agg(g.subjects))[1], (array_agg(g.description))[1], (array_agg(g.meta_source))[1],
               (array_agg(g.cover_id ORDER BY (g.cover_id IS NULL), g.updated_at DESC))[1],
               max(g.cover_checked_at), max(g.updated_at), 'migration', 'migration'
        FROM _m8 g
        WHERE NOT (g.item_type IN ('book', 'magazine', 'cd') AND g.ident IS NOT NULL)
        GROUP BY g.tenant_id, g.item_type, g.sig;
        GET DIAGNOSTICS n_private = ROW_COUNT;

        -- Exemplare verknüpfen
        UPDATE items i SET meta_id = r.id
        FROM _m8 m JOIN meta_records r ON r.tenant_id IS NULL AND r.item_type = m.item_type AND r.ident = m.ident
        WHERE i.inv_no = m.inv_no AND m.item_type IN ('book', 'magazine', 'cd') AND m.ident IS NOT NULL;

        UPDATE items i SET meta_id = r.id
        FROM _m8 m JOIN meta_records r ON r.tenant_id = m.tenant_id AND r.item_type = m.item_type AND r.sig = m.sig
        WHERE i.inv_no = m.inv_no AND NOT (m.item_type IN ('book', 'magazine', 'cd') AND m.ident IS NOT NULL);

        SELECT count(*) INTO n_missing FROM items WHERE meta_id IS NULL;
        IF n_missing > 0 THEN
            RAISE EXCEPTION 'Migration v8: % Exemplare ohne Katalogsatz', n_missing;
        END IF;

        -- bisheriger Zwischenspeicher (Version 7): Einträge ohne Exemplar bleiben als gemeinsame Sätze ohne Exemplar erhalten,
        -- sofern es für die Kennung noch keinen Satz gibt
        IF to_regclass('public.meta_cache') IS NOT NULL THEN
            INSERT INTO meta_records (tenant_id, item_type, title, creator, isbn, issn, ean, publisher, pub_year, edition, series, pages, language,
                                      subjects, description, meta_source, cover_id, hits, fetched_at, last_used_at, created_by, updated_by)
            SELECT NULL, x.t, x.title, x.creator, x.isbn, x.issn, x.ean, x.publisher, x.pub_year, x.edition, x.series, x.pages, x.language, x.subjects,
                   x.description, x.meta_source, x.cover_id, x.hits, x.fetched_at, x.last_used_at, 'migration', 'migration'
            FROM (
                SELECT DISTINCT ON (y.t, y.ident) y.*
                FROM (
                    SELECT z.*, bib_meta_ident(z.t, z.isbn, z.ean, z.issn, z.title) AS ident,
                           (CASE WHEN z.creator IS NOT NULL THEN 1 ELSE 0 END + CASE WHEN z.publisher IS NOT NULL THEN 1 ELSE 0 END +
                            CASE WHEN z.pub_year IS NOT NULL THEN 1 ELSE 0 END + CASE WHEN z.subjects IS NOT NULL THEN 1 ELSE 0 END +
                            CASE WHEN z.description IS NOT NULL THEN 2 ELSE 0 END + CASE WHEN z.cover_id IS NOT NULL THEN 2 ELSE 0 END) AS score
                    FROM (
                        SELECT left(btrim(c.title), 300) AS title,
                               coalesce(nullif(c.item_type, ''), nullif(c.record->>'itemType', ''), 'book') AS t,
                               left(nullif(btrim(c.record->>'creator'), ''), 2000)    AS creator,
                               left(nullif(btrim(c.record->>'isbn'), ''), 40)         AS isbn,
                               left(nullif(btrim(c.record->>'issn'), ''), 20)         AS issn,
                               left(nullif(btrim(c.record->>'ean'), ''), 20)          AS ean,
                               left(nullif(btrim(c.record->>'publisher'), ''), 200)   AS publisher,
                               CASE WHEN c.record->>'pubYear' ~ '^[0-9]{4}$' THEN c.record->>'pubYear' END AS pub_year,
                               left(nullif(btrim(c.record->>'edition'), ''), 120)     AS edition,
                               left(nullif(btrim(c.record->>'series'), ''), 200)      AS series,
                               left(nullif(btrim(c.record->>'pages'), ''), 80)        AS pages,
                               left(nullif(btrim(c.record->>'language'), ''), 40)     AS language,
                               left(nullif(btrim(c.record->>'subjects'), ''), 500)    AS subjects,
                               left(nullif(btrim(c.record->>'description'), ''), 4000) AS description,
                               left(coalesce(nullif(btrim(c.record->>'metaSource'), ''), c.source), 60) AS meta_source,
                               (SELECT im.id FROM images im WHERE c.record->>'coverId' ~ '^[0-9]{1,18}$' AND im.id = (c.record->>'coverId')::bigint) AS cover_id,
                               c.hits, c.fetched_at, c.last_used_at
                        FROM meta_cache c
                        WHERE btrim(c.title) <> ''
                    ) z
                    WHERE z.t IN ('book', 'magazine', 'cd')
                ) y
                WHERE y.ident IS NOT NULL
                  AND NOT EXISTS (SELECT 1 FROM meta_records r WHERE r.tenant_id IS NULL AND r.item_type = y.t AND r.ident = y.ident)
                ORDER BY y.t, y.ident, y.score DESC, y.fetched_at DESC
            ) x;
            GET DIAGNOSTICS n_cache = ROW_COUNT;
            DROP TABLE meta_cache;
        ELSE
            n_cache := 0;
        END IF;

        ALTER TABLE items ALTER COLUMN meta_id SET NOT NULL;

        -- die Katalogspalten und die davon abhängigen Suchtexte verschwinden aus items
        ALTER TABLE items DROP COLUMN IF EXISTS search_text;
        ALTER TABLE items DROP COLUMN IF EXISTS work_key;
        ALTER TABLE items DROP COLUMN title, DROP COLUMN creator, DROP COLUMN isbn, DROP COLUMN issn, DROP COLUMN ean, DROP COLUMN publisher,
                          DROP COLUMN pub_year, DROP COLUMN edition, DROP COLUMN series, DROP COLUMN pages, DROP COLUMN language,
                          DROP COLUMN subjects, DROP COLUMN description, DROP COLUMN meta_source, DROP COLUMN cover_id, DROP COLUMN cover_checked_at;
        ALTER TABLE items ADD COLUMN search_text text GENERATED ALWAYS AS (
            lower(inv_no || ' ' || coalesce(serial_no, '') || ' ' || coalesce(category, ''))
        ) STORED;

        IF n_items > 0 THEN
            INSERT INTO audit_log (actor, action, target, details)
            VALUES ('migration', 'meta.migrate', NULL,
                    jsonb_build_object('items', n_items, 'sharedRecords', n_global, 'privateRecords', n_private, 'cacheRecords', n_cache,
                                       'titleConflicts', n_conflicts, 'titleConflictList', conflict_list));
        END IF;

        INSERT INTO schema_version (version) VALUES (8);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 9: Geräte aus dem Active Directory (Computerobjekte der Schul-OU als Medien)
--   device_types     (bis Schema 12) Gerätetypen. Ab Schema 13 entfallen: Der Typ ist die Grundart (item_kinds); Name = Bezeichnung der Grundart.
--   device_prefixes  Zuordnung "Präfix des Gerätenamens -> Grundart" (längster Treffer gewinnt; kind_key NULL = nicht übernehmen).
--                    Bis Schema 12 verwies die Spalte type_id auf device_types; Schema 13 ersetzt sie durch kind_key.
--   items.ad_*       Verknüpfung eines Exemplars mit seinem Computerobjekt (Schlüssel des Abgleichs ist ad_name)
--   device_sync_state  Ergebnis des letzten Abgleichs je Schule (Zähler, nicht zugeordnete Gerätenamen, Probleme)
-- Rein ergänzend; vorhandene Daten bleiben unverändert.
-- device_types und type_id werden nur angelegt, solange Schema 13 fehlt (die Umstellung unten liest sie und entfernt sie danach).
-- ===========================================================================
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 13) THEN
        CREATE TABLE IF NOT EXISTS device_types (
            id          bigserial   PRIMARY KEY,
            name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
            item_type   text        NOT NULL CHECK (item_type IN ('tablet', 'equipment')),
            name_is_inv boolean     NOT NULL DEFAULT true,
            note        text        CHECK (length(note) <= 300),
            created_at  timestamptz NOT NULL DEFAULT now(),
            created_by  text,
            updated_at  timestamptz NOT NULL DEFAULT now(),
            updated_by  text
        );
        CREATE UNIQUE INDEX IF NOT EXISTS device_types_name ON device_types (lower(name));

        CREATE TABLE IF NOT EXISTS device_prefixes (
            id         bigserial   PRIMARY KEY,
            prefix     text        NOT NULL CHECK (prefix ~ '^[A-Z0-9][A-Z0-9._-]{0,19}$'),
            type_id    bigint      REFERENCES device_types(id) ON DELETE RESTRICT,
            note       text        CHECK (length(note) <= 300),
            created_at timestamptz NOT NULL DEFAULT now(),
            created_by text,
            updated_at timestamptz NOT NULL DEFAULT now(),
            updated_by text
        );
        CREATE UNIQUE INDEX IF NOT EXISTS device_prefixes_prefix ON device_prefixes (prefix);
    END IF;
END
$mig$;

CREATE TABLE IF NOT EXISTS device_sync_state (
    tenant_id text        PRIMARY KEY REFERENCES tenants(id) ON DELETE CASCADE,
    run_at    timestamptz NOT NULL,
    summary   jsonb       NOT NULL
);

DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 9) THEN
        ALTER TABLE items ADD COLUMN IF NOT EXISTS ad_name          text        CHECK (ad_name = upper(ad_name) AND length(ad_name) BETWEEN 1 AND 63);
        ALTER TABLE items ADD COLUMN IF NOT EXISTS ad_dn            text;
        ALTER TABLE items ADD COLUMN IF NOT EXISTS ad_data          jsonb;
        ALTER TABLE items ADD COLUMN IF NOT EXISTS ad_last_sync     timestamptz;
        ALTER TABLE items ADD COLUMN IF NOT EXISTS ad_missing_since timestamptz;
        ALTER TABLE items ADD COLUMN IF NOT EXISTS ad_auto_retired  boolean     NOT NULL DEFAULT false;
        ALTER TABLE items ADD COLUMN IF NOT EXISTS device_type_id   bigint      REFERENCES device_types(id) ON DELETE SET NULL;

        -- Der Gerätename gehört zum Suchtext (bei Typen ohne "Name = Inventarnummer" ist er sonst nirgends zu finden)
        DROP VIEW IF EXISTS item_full;
        ALTER TABLE items DROP COLUMN IF EXISTS search_text;
        ALTER TABLE items ADD COLUMN search_text text GENERATED ALWAYS AS (
            lower(inv_no || ' ' || coalesce(serial_no, '') || ' ' || coalesce(category, '') || ' ' || coalesce(ad_name, ''))
        ) STORED;

        INSERT INTO schema_version (version) VALUES (9);
    END IF;
END
$mig$;

-- Schema 10 (Anwendung 11.0.0): "ausleihbar" (Ausleihe und Vormerken) und "reservierbar" (Kalender, Spalte bookable) sind getrennte Freigaben.
-- Vorhandene Medien waren bisher alle ausleihbar und bleiben es. Neue Medien legt die ANWENDUNG immer mit ausdrücklich
-- gesetztem Wert an (Voreinstellung dort: nicht ausleihbar, nicht reservierbar); der Spaltenvorgabewert "true" gilt nur für
-- Einträge, die ohne die Anwendung entstehen (SQL, Importwerkzeuge wie Koha-Import), damit diese wie bisher ausleihbar sind.
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 10) THEN
        ALTER TABLE items ADD COLUMN IF NOT EXISTS loanable boolean NOT NULL DEFAULT true;
        INSERT INTO schema_version (version) VALUES (10);
    END IF;
END
$mig$;
CREATE INDEX IF NOT EXISTS items_loanable ON items (tenant_id) WHERE loanable;
CREATE UNIQUE INDEX IF NOT EXISTS items_ad_name ON items (ad_name) WHERE ad_name IS NOT NULL;
CREATE INDEX IF NOT EXISTS items_ad_tenant ON items (tenant_id) WHERE ad_name IS NOT NULL;

CREATE INDEX IF NOT EXISTS items_meta ON items (meta_id);

-- gemeinsame Sätze: je Typ und Kennung höchstens einer (verhindert doppelte Sätze bei gleichzeitiger Aufnahme)
CREATE UNIQUE INDEX IF NOT EXISTS meta_records_ident ON meta_records (item_type, ident) WHERE tenant_id IS NULL AND ident IS NOT NULL;

-- Lesesicht: Exemplar mit den Katalogfeldern seines Satzes. Wie früher "items" aufgebaut (gleiche Spaltennamen);
-- geschrieben wird immer in items bzw. meta_records.
DROP VIEW IF EXISTS item_full;
CREATE VIEW item_full AS
SELECT i.inv_no, i.tenant_id, i.item_type,
       m.title, m.creator, m.isbn, m.issn, m.ean, m.publisher, m.pub_year, m.edition, m.series, m.pages, m.language, m.subjects, m.description,
       m.meta_source, m.cover_id, m.cover_checked_at, m.subject_keys,
       i.serial_no, i.category, i.location, i.item_condition, i.notes, i.status, i.bookable, i.loanable, i.acquired_year, i.group_id,
       i.created_at, i.created_by, i.updated_at, i.updated_by,
       i.meta_id, m.tenant_id AS meta_tenant, m.version AS meta_version, m.work_key,
       i.search_text || ' ' || m.search_text AS search_text,
       i.ad_name, i.ad_dn, i.ad_data, i.ad_last_sync, i.ad_missing_since, i.ad_auto_retired
FROM items i
JOIN meta_records m ON m.id = i.meta_id;

-- ===========================================================================
-- Version 11: Automatische Sicherung (Einstellungen der Schulträger-Administration, Verlauf der Läufe)
-- ===========================================================================
-- Genau eine Zeile (id = 1). path = '' bedeutet: Standardpfad (Backup.DefaultPath bzw. Standard der Plattform).
--   mode       hours  = alle every_hours Stunden | daily = täglich um at_time | weekly = wöchentlich am Wochentag weekday (1 = Montag) um at_time
--   contents   kommagetrennte Schlüssel: catalog, loans, images, audit, mailqueue, config
--   schedule_since  Zeitpunkt der letzten Änderung am Zeitplan (verhindert, dass eine Zeitänderung sofort eine Sicherung auslöst)
CREATE TABLE IF NOT EXISTS backup_settings (
    id             smallint    PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    enabled        boolean     NOT NULL DEFAULT false,
    mode           text        NOT NULL DEFAULT 'daily' CHECK (mode IN ('hours', 'daily', 'weekly')),
    every_hours    integer     NOT NULL DEFAULT 24 CHECK (every_hours BETWEEN 1 AND 168),
    at_time        text        NOT NULL DEFAULT '02:00' CHECK (at_time ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'),
    weekday        smallint    NOT NULL DEFAULT 1 CHECK (weekday BETWEEN 1 AND 7),
    path           text        NOT NULL DEFAULT '' CHECK (length(path) <= 500),
    keep_count     integer     NOT NULL DEFAULT 14 CHECK (keep_count BETWEEN 1 AND 365),
    contents       text        NOT NULL DEFAULT 'catalog,loans,images,audit,config' CHECK (length(contents) <= 200),
    schedule_since timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    updated_by     text
);
INSERT INTO backup_settings (id) VALUES (1) ON CONFLICT DO NOTHING;

-- Verlauf der Sicherungsläufe (die letzten 200 bleiben erhalten). status: running | ok | failed
CREATE TABLE IF NOT EXISTS backup_runs (
    id          bigserial   PRIMARY KEY,
    started_at  timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    kind        text        NOT NULL CHECK (kind IN ('auto', 'manual')),     -- auto = nach Zeitplan, manual = „Jetzt sichern“
    started_by  text        NOT NULL DEFAULT 'system',
    status      text        NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'ok', 'failed')),
    message     text        NOT NULL DEFAULT '',
    folder      text,
    path        text,
    size_bytes  bigint,
    contents    text        NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS backup_runs_started ON backup_runs (started_at DESC);

INSERT INTO schema_version (version) VALUES (11) ON CONFLICT DO NOTHING;

-- ===========================================================================
-- Version 12: Frei definierbare Grundarten (Medienarten)
-- ===========================================================================
-- Eine Grundart bestimmt, wie sich ein Medium verhält (Leihfrist, Nummernmuster, Schadenarten, Anzeige in Filter und Statistik).
-- Die fünf bisherigen Arten sind eingebaut (builtin) und unveränderlich; der Schulträger legt weitere an.
--   key            technischer Schlüssel (a–z, 0–9, _), unveränderlich; wird in items.item_type & Co. gespeichert
--   label/label_pl Bezeichnung in der Einzahl/Mehrzahl, icon = Symbol (Emoji), creator_label = Bezeichnung des Feldes "Urheber" (z. B. Hersteller)
--   loan_days      Leihfrist in Tagen (ab Schema 18 für alle Arten; Abweichungen je Schule in tenant_kind_days)
--   device         true = Gerät/Gegenstand ohne bibliografische Daten (kein Katalogabruf, nicht im Stöbern, nicht selbst verlängerbar);
--                  false = Buch, Zeitschrift, CD. Frei definierte Arten sind immer true.
--   like_type      Vorlage der Schadenarten: tablet | equipment | NULL (keine). Neue Art erhält die Schadenarten dieser Vorlage.
CREATE TABLE IF NOT EXISTS item_kinds (
    key           text        PRIMARY KEY CHECK (key ~ '^[a-z][a-z0-9_]{1,29}$'),
    label         text        NOT NULL CHECK (length(label) BETWEEN 1 AND 40),
    label_pl      text        NOT NULL CHECK (length(label_pl) BETWEEN 1 AND 40),
    icon          text        NOT NULL DEFAULT '📦' CHECK (length(icon) BETWEEN 1 AND 16),
    creator_label text        NOT NULL DEFAULT 'Hersteller' CHECK (length(creator_label) BETWEEN 1 AND 30),
    loan_days     integer     CHECK (loan_days BETWEEN 1 AND 365),
    device        boolean     NOT NULL DEFAULT true,
    like_type     text        CHECK (like_type IN ('tablet', 'equipment')),
    builtin       boolean     NOT NULL DEFAULT false,
    note          text        CHECK (length(note) <= 300),
    created_at    timestamptz NOT NULL DEFAULT now(),
    created_by    text,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    updated_by    text
);
CREATE UNIQUE INDEX IF NOT EXISTS item_kinds_label    ON item_kinds (lower(label));
CREATE UNIQUE INDEX IF NOT EXISTS item_kinds_label_pl ON item_kinds (lower(label_pl));

-- Erstausstattung (ab Version 18 normale Grundarten, die der Schulträger ändern und – wenn unbenutzt – löschen kann). Mit Leihfrist, weil die Spalte
-- ab Schema 18 NOT NULL ist (die Prüfung greift auch bei ON CONFLICT DO NOTHING).
INSERT INTO item_kinds (key, label, label_pl, icon, creator_label, loan_days, device, builtin) VALUES
    ('book',      'Buch',          'Bücher',        '📕', 'Autor',       28, false, true),
    ('magazine',  'Zeitschrift',   'Zeitschriften', '📰', 'Herausgeber', 28, false, true),
    ('cd',        'CD',            'CDs',           '💿', 'Interpret',   28, false, true),
    ('tablet',    'Tablet',        'Tablets',       '📱', 'Hersteller',  7,  true,  true),
    ('equipment', 'Arbeitsmittel', 'Arbeitsmittel', '🧰', 'Hersteller',  14, true,  true)
ON CONFLICT (key) DO NOTHING;

-- Die festen Prüflisten ('book', 'magazine', …) werden durch Verweise auf item_kinds ersetzt. Bei damage_types (Liste von Arten)
-- bleibt nur die Mindestzahl; die Schlüssel prüft die Anwendung.
DO $mig$
DECLARE c record;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 12) THEN
        FOR c IN
            SELECT k.conrelid::regclass::text AS tbl, k.conname
            FROM pg_constraint k
            WHERE k.contype = 'c'
              AND k.conrelid IN ('items'::regclass, 'inv_patterns'::regclass, 'categories'::regclass, 'inv_series'::regclass,
                                 'damage_types'::regclass, 'meta_records'::regclass, 'device_types'::regclass)
              AND pg_get_constraintdef(k.oid) LIKE '%''equipment''%'
        LOOP
            EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I', c.tbl, c.conname);
        END LOOP;

        ALTER TABLE damage_types ADD CONSTRAINT damage_types_item_types_check CHECK (cardinality(item_types) >= 1);
        ALTER TABLE items        ADD CONSTRAINT items_item_type_fk        FOREIGN KEY (item_type) REFERENCES item_kinds (key);
        ALTER TABLE meta_records ADD CONSTRAINT meta_records_item_type_fk FOREIGN KEY (item_type) REFERENCES item_kinds (key);
        ALTER TABLE inv_patterns ADD CONSTRAINT inv_patterns_item_type_fk FOREIGN KEY (item_type) REFERENCES item_kinds (key) ON DELETE CASCADE;
        ALTER TABLE categories   ADD CONSTRAINT categories_item_type_fk   FOREIGN KEY (item_type) REFERENCES item_kinds (key);
        ALTER TABLE inv_series   ADD CONSTRAINT inv_series_item_type_fk   FOREIGN KEY (item_type) REFERENCES item_kinds (key);
        ALTER TABLE device_types ADD CONSTRAINT device_types_item_type_fk FOREIGN KEY (item_type) REFERENCES item_kinds (key);

        INSERT INTO schema_version (version) VALUES (12);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 13: Gerätetypen gehen in den Grundarten auf
-- ===========================================================================
-- Ein Gerätetyp war bisher eine zweite Ebene über der Grundart (Name, Grundart, "Gerätename = Inventarnummer", Präfixe). Jetzt gibt es nur noch
-- die Grundart: Ihre Bezeichnung ist der Name (Kategorie und Titel der Geräte aus dem AD), name_is_inv die Regel für die Inventarnummer, und die
-- Präfix-Zuordnung (device_prefixes.kind_key) verweist unmittelbar auf eine Grundart für Geräte.
--   item_kinds.name_is_inv   true = Name des Computerobjekts ist die Inventarnummer; false = Nummer nach dem Muster der Grundart
-- Umstellung je vorhandenem Gerätetyp (in der Reihenfolge der Anlage):
--   * heißt der Typ wie die Grundart, auf die er verwies (z. B. "Tablet" -> Tablet), wird er diese Grundart (nur name_is_inv wird übernommen);
--   * sonst entsteht eine eigene Grundart (Bezeichnung = Typname, höchstens 40 Zeichen; bei Namensgleichheit mit einer anderen Grundart " (Gerät)" dahinter)
--     mit Symbol, Hersteller-Bezeichnung, Schadenarten-Vorlage und Leihfrist der bisherigen Grundart. Bei Tablet/Arbeitsmittel hatte jede Schule ihre eigene
--     Leihfrist: Die häufigste wird die Leihfrist der neuen Grundart, abweichende Schulen behalten ihren Wert über die Kategorie (categories.loan_days).
--     Die neue Grundart erhält ein eigenes Nummernmuster und gilt in allen Schadenarten, in denen die bisherige Grundart galt.
--     Die Geräte (items.item_type) und ihre schulinternen Katalogsätze wechseln in die neue Grundart; Präfixe verweisen auf sie.
--   * Danach entfallen items.device_type_id, device_prefixes.type_id und die Tabelle device_types.
ALTER TABLE item_kinds      ADD COLUMN IF NOT EXISTS name_is_inv boolean NOT NULL DEFAULT true;
ALTER TABLE device_prefixes ADD COLUMN IF NOT EXISTS kind_key    text    REFERENCES item_kinds (key) ON DELETE RESTRICT;

DO $mig$
DECLARE
    t        record;
    b        record;
    r        record;
    s        record;
    nkey     text;
    base     text;
    lbl      text;
    cand     text;
    suffix   text;
    n        integer;
    ln       integer;
    ldays    integer;
    likek    text;
    letters  text;
    lead     text;
    used     text[];
    nid      bigint;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 13) THEN
        FOR t IN SELECT * FROM device_types ORDER BY id LOOP
            SELECT * INTO b FROM item_kinds WHERE key = t.item_type;

            IF lower(b.label) = lower(t.name) THEN
                -- Der Typ trägt den Namen seiner Grundart: er ist diese Grundart
                nkey := b.key;
                UPDATE item_kinds SET name_is_inv = t.name_is_inv, updated_at = now(), updated_by = coalesce(t.updated_by, 'schema-13') WHERE key = nkey;
            ELSE
                -- Bezeichnung: höchstens 40 Zeichen und weder als Einzahl noch als Mehrzahl bei einer anderen Grundart vorhanden
                lbl := btrim(left(regexp_replace(t.name, '\s+', ' ', 'g'), 40));
                cand := lbl; n := 1;
                WHILE EXISTS (SELECT 1 FROM item_kinds k WHERE lower(k.label) = lower(cand) OR lower(k.label_pl) = lower(cand)) LOOP
                    n := n + 1;
                    IF n = 2 THEN suffix := ' (Gerät)'; ELSE suffix := ' (Gerät ' || n::text || ')'; END IF;
                    cand := btrim(left(lbl, 40 - length(suffix))) || suffix;
                    EXIT WHEN n > 99;
                END LOOP;

                -- Schlüssel wie in der Anwendung: a–z, 0–9, _; beginnt mit einem Buchstaben; höchstens 26 Zeichen plus Zähler
                base := lower(cand);
                base := replace(replace(replace(replace(base, 'ä', 'ae'), 'ö', 'oe'), 'ü', 'ue'), 'ß', 'ss');
                base := translate(base, 'àáâãåçèéêëìíîïñòóôõøùúûýÿ', 'aaaaaceeeeiiiinooooouuuyy');
                base := btrim(regexp_replace(base, '[^a-z0-9]+', '_', 'g'), '_');
                IF base = '' THEN base := 'art'; END IF;
                IF base !~ '^[a-z]' THEN base := 'k_' || base; END IF;
                IF length(base) < 2 THEN base := 'art_' || base; END IF;
                IF length(base) > 26 THEN base := rtrim(left(base, 26), '_'); END IF;
                nkey := base; n := 2;
                WHILE EXISTS (SELECT 1 FROM item_kinds WHERE key = nkey) LOOP
                    nkey := base || '_' || n::text;
                    n := n + 1;
                END LOOP;

                -- Leihfrist und Schadenarten-Vorlage der bisherigen Grundart
                IF b.key = 'tablet' THEN
                    SELECT mode() WITHIN GROUP (ORDER BY loan_days_tablet) INTO ldays FROM tenants;
                ELSIF b.key = 'equipment' THEN
                    SELECT mode() WITHIN GROUP (ORDER BY loan_days_equipment) INTO ldays FROM tenants;
                ELSE
                    ldays := b.loan_days;
                END IF;
                ldays := coalesce(ldays, CASE WHEN b.key = 'tablet' THEN 7 ELSE 14 END);
                likek := CASE WHEN b.key IN ('tablet', 'equipment') THEN b.key ELSE b.like_type END;

                INSERT INTO item_kinds (key, label, label_pl, icon, creator_label, loan_days, device, like_type, builtin, note, name_is_inv, created_by, updated_by)
                VALUES (nkey, cand, cand, b.icon, b.creator_label, ldays, true, likek, false, t.note, t.name_is_inv,
                        coalesce(t.created_by, 'schema-13'), coalesce(t.updated_by, 'schema-13'));

                -- Nummernmuster: die ersten Buchstaben des Schlüssels, die noch kein anderes Muster/kein Nummernkreis nutzt
                SELECT coalesce(array_agg(DISTINCT upper(split_part(x.p, '{', 1))), ARRAY[]::text[]) INTO used
                FROM (SELECT pattern AS p FROM inv_patterns UNION ALL SELECT pattern FROM inv_series) x;
                letters := regexp_replace(upper(nkey), '[^A-Z]', '', 'g');
                IF length(letters) < 2 THEN letters := letters || 'XX'; END IF;
                lead := NULL;
                FOR ln IN 2..5 LOOP
                    EXIT WHEN length(letters) < ln;
                    IF NOT (left(letters, ln) = ANY (used)) THEN lead := left(letters, ln); EXIT; END IF;
                END LOOP;
                IF lead IS NULL THEN
                    FOR ln IN 1..99 LOOP
                        IF NOT (('K' || lpad(ln::text, 2, '0')) = ANY (used)) THEN lead := 'K' || lpad(ln::text, 2, '0'); EXIT; END IF;
                    END LOOP;
                END IF;
                IF lead IS NULL THEN lead := 'KX'; END IF;
                INSERT INTO inv_patterns (item_type, pattern, updated_by) VALUES (nkey, lead || '{YY}-{NNNN}', 'schema-13');

                -- Schadenarten der bisherigen Grundart gelten auch für die neue
                UPDATE damage_types SET item_types = array_append(item_types, nkey), updated_at = now(), updated_by = 'schema-13'
                WHERE b.key = ANY (item_types) AND NOT (nkey = ANY (item_types));

                -- Leihfrist je Schule: weicht der bisherige Wert vom neuen Vorgabewert ab, bleibt er über die Kategorie der Geräte erhalten
                IF b.key IN ('tablet', 'equipment') THEN
                    FOR s IN
                        SELECT DISTINCT i.tenant_id, coalesce(i.category, t.name) AS cat,
                               CASE WHEN b.key = 'tablet' THEN te.loan_days_tablet ELSE te.loan_days_equipment END AS days
                        FROM items i JOIN tenants te ON te.id = i.tenant_id
                        WHERE i.device_type_id = t.id
                    LOOP
                        IF s.days <> ldays AND length(s.cat) BETWEEN 1 AND 80 THEN
                            INSERT INTO categories (tenant_id, name) VALUES (s.tenant_id, s.cat) ON CONFLICT DO NOTHING;
                            UPDATE categories SET loan_days = s.days WHERE tenant_id = s.tenant_id AND lower(name) = lower(s.cat) AND loan_days IS NULL;
                        END IF;
                    END LOOP;
                END IF;
                -- Kategorien dieses Namens galten für die bisherige Grundart: jetzt für alle (die Geräte haben eine neue Grundart)
                UPDATE categories SET item_type = NULL WHERE item_type = b.key AND lower(name) = lower(t.name);

                -- Katalogsätze der Geräte: schulinterne und nur von diesen Geräten genutzte Sätze wechseln die Art, alle anderen werden je Schule kopiert
                FOR r IN SELECT DISTINCT i.tenant_id, i.meta_id FROM items i WHERE i.device_type_id = t.id LOOP
                    IF EXISTS (SELECT 1 FROM meta_records m WHERE m.id = r.meta_id AND m.tenant_id IS NOT NULL)
                       AND NOT EXISTS (SELECT 1 FROM items o WHERE o.meta_id = r.meta_id AND o.device_type_id IS DISTINCT FROM t.id) THEN
                        UPDATE meta_records SET item_type = nkey WHERE id = r.meta_id;
                    ELSE
                        INSERT INTO meta_records (tenant_id, item_type, title, creator, isbn, issn, ean, publisher, pub_year, edition, series, pages, language, subjects,
                                                  description, meta_source, cover_id, cover_checked_at, created_by, updated_by)
                        SELECT r.tenant_id, nkey, title, creator, isbn, issn, ean, publisher, pub_year, edition, series, pages, language, subjects,
                               description, meta_source, cover_id, cover_checked_at, created_by, updated_by
                        FROM meta_records WHERE id = r.meta_id
                        RETURNING id INTO nid;
                        UPDATE items SET meta_id = nid WHERE device_type_id = t.id AND meta_id = r.meta_id AND tenant_id = r.tenant_id;
                        DELETE FROM meta_records m
                        WHERE m.id = r.meta_id AND NOT EXISTS (SELECT 1 FROM items o WHERE o.meta_id = m.id)
                          AND (m.tenant_id IS NOT NULL OR coalesce(m.meta_source, 'manual') = 'manual');
                    END IF;
                END LOOP;
                UPDATE items SET item_type = nkey WHERE device_type_id = t.id;
            END IF;

            UPDATE device_prefixes SET kind_key = nkey WHERE type_id = t.id;
        END LOOP;

        ALTER TABLE device_prefixes DROP COLUMN IF EXISTS type_id;
        ALTER TABLE items DROP COLUMN IF EXISTS device_type_id;
        DROP TABLE IF EXISTS device_types;

        INSERT INTO schema_version (version) VALUES (13);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 14: Etiketten-Layouts
-- ===========================================================================
-- Der Schulträger legt Layouts für den Etikettendruck an: Bogen- bzw. Rollenformat, Etikettenmaße, Raster und frei platzierte Felder
-- (Text mit Variablen wie {invNo} oder {title}, Barcode, Linie, Rahmen). Die Schulen wählen beim Druck eines der Layouts.
--   spec        das Layout als JSON (Aufbau und Prüfung: lib/Labels.ps1, Darstellung: www/app.js); alle Maße in Millimetern
--   is_default  genau ein Layout ist Standard (wird beim Druck vorgewählt)
CREATE TABLE IF NOT EXISTS label_layouts (
    id         bigserial   PRIMARY KEY,
    name       text        NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    note       text        CHECK (length(note) <= 300),
    is_default boolean     NOT NULL DEFAULT false,
    spec       jsonb       NOT NULL CHECK (jsonb_typeof(spec) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    created_by text,
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by text
);
CREATE UNIQUE INDEX IF NOT EXISTS label_layouts_name        ON label_layouts (lower(name));
CREATE UNIQUE INDEX IF NOT EXISTS label_layouts_one_default ON label_layouts (is_default) WHERE is_default;

DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 14) THEN
        -- Zwei Layouts zum Start: das bisherige Format (62 x 31 mm, drei Spalten auf A4) als Standard und dasselbe Etikett für einen Etikettendrucker mit Rolle
        IF NOT EXISTS (SELECT 1 FROM label_layouts) THEN
            INSERT INTO label_layouts (name, note, is_default, spec, created_by, updated_by) VALUES
            ('Standard 62 × 31 mm (Bogen A4)', 'Das bisherige Etikett: 62 × 31 mm, drei Spalten auf A4 mit 8 mm Rand.', true,
             '{"v":1,"mode":"sheet","page":{"paper":"A4","width":210,"height":297,"marginTop":8,"marginLeft":8},"grid":{"cols":3,"rows":9,"gapX":0,"gapY":0},"label":{"width":62,"height":31,"border":true,"radius":0},"elements":[{"type":"text","x":3,"y":2,"w":56,"h":3,"text":"{tenantName}","size":7,"bold":false,"italic":false,"upper":true,"align":"left","valign":"top","font":"sans","lines":1,"fit":false},{"type":"text","x":3,"y":5.5,"w":56,"h":7.5,"text":"{title}","size":8.5,"bold":true,"italic":false,"upper":false,"align":"left","valign":"top","font":"sans","lines":2,"fit":true},{"type":"barcode","x":3,"y":14,"w":56,"h":9,"text":"{invNo}","size":8,"showText":false},{"type":"text","x":3,"y":24,"w":56,"h":4,"text":"{invNo}","size":8,"bold":false,"italic":false,"upper":false,"align":"center","valign":"middle","font":"mono","lines":1,"fit":false}]}'::jsonb,
             'system', 'system'),
            ('Etikettendrucker 62 × 31 mm (Rolle)', 'Einzeletiketten auf der Rolle: ein Etikett je Seite, ohne Rand.', false,
             '{"v":1,"mode":"roll","page":{"paper":"custom","width":62,"height":31,"marginTop":0,"marginLeft":0},"grid":{"cols":1,"rows":1,"gapX":0,"gapY":0},"label":{"width":62,"height":31,"border":false,"radius":0},"elements":[{"type":"text","x":3,"y":2,"w":56,"h":3,"text":"{tenantName}","size":7,"bold":false,"italic":false,"upper":true,"align":"left","valign":"top","font":"sans","lines":1,"fit":false},{"type":"text","x":3,"y":5.5,"w":56,"h":7.5,"text":"{title}","size":8.5,"bold":true,"italic":false,"upper":false,"align":"left","valign":"top","font":"sans","lines":2,"fit":true},{"type":"barcode","x":3,"y":14,"w":56,"h":9,"text":"{invNo}","size":8,"showText":false},{"type":"text","x":3,"y":24,"w":56,"h":4,"text":"{invNo}","size":8,"bold":false,"italic":false,"upper":false,"align":"center","valign":"middle","font":"mono","lines":1,"fit":false}]}'::jsonb,
             'system', 'system');
        END IF;
        INSERT INTO schema_version (version) VALUES (14);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 15: Metadaten-Manager. Katalogdaten lassen sich mit den Katalogquellen (DNB, K10plus, Google Books, Open Library ...) abgleichen;
--   je Grundart schaltbar (item_kinds.meta_sync). Unterschiede stehen in meta_sync_results; daraus entsteht nach Einzelfallentscheidung ein
--   Änderungsvorschlag (meta_changes, origin = 'sync'), den ALLE Schulen mit Exemplaren des Titels bestätigen müssen (meta_change_votes).
-- ===========================================================================
ALTER TABLE item_kinds   ADD COLUMN IF NOT EXISTS meta_sync boolean NOT NULL DEFAULT false;
ALTER TABLE meta_records ADD COLUMN IF NOT EXISTS sync_checked_at timestamptz;      -- letzter Abgleich mit den Katalogquellen
CREATE INDEX IF NOT EXISTS meta_records_sync_todo ON meta_records (sync_checked_at NULLS FIRST) WHERE tenant_id IS NULL;

-- Ergebnis des letzten Abgleichs je Katalogsatz. fields: { "feld": { "current": ..., "external": ... } } nur für Felder mit Unterschied.
-- Verwerfen (dismissed_*) gilt, solange sich das Ergebnis nicht ändert (sig = Prüfsumme von fields).
CREATE TABLE IF NOT EXISTS meta_sync_results (
    record_id     bigint      PRIMARY KEY REFERENCES meta_records(id) ON DELETE CASCADE,
    checked_at    timestamptz NOT NULL DEFAULT now(),
    status        text        NOT NULL CHECK (status IN ('diff', 'same', 'notfound', 'error')),
    fields        jsonb       NOT NULL DEFAULT '{}'::jsonb,
    sources       text[]      NOT NULL DEFAULT '{}',
    message       text        CHECK (length(message) <= 300),
    sig           text,
    dismissed_at  timestamptz,
    dismissed_by  text,
    dismissed_sig text
);
CREATE INDEX IF NOT EXISTS meta_sync_results_open ON meta_sync_results (checked_at DESC) WHERE status = 'diff' AND dismissed_at IS NULL;

-- Änderungsvorschläge: Herkunft (Bearbeiten eines Mediums oder Abgleich) und Quellen. Ein Vorschlag der Schulträger-Administration hat keine Schule.
ALTER TABLE meta_changes ALTER COLUMN tenant_id DROP NOT NULL;
ALTER TABLE meta_changes ADD COLUMN IF NOT EXISTS origin  text NOT NULL DEFAULT 'edit';
ALTER TABLE meta_changes ADD COLUMN IF NOT EXISTS sources text[];
DROP INDEX IF EXISTS meta_changes_one_pending;
CREATE UNIQUE INDEX IF NOT EXISTS meta_changes_one_pending_edit ON meta_changes (record_id, tenant_id) WHERE status = 'pending' AND origin = 'edit';
CREATE UNIQUE INDEX IF NOT EXISTS meta_changes_one_pending_sync ON meta_changes (record_id) WHERE status = 'pending' AND origin = 'sync';

-- Bestätigungen der Schulen zu einem Vorschlag aus dem Abgleich. Eine Ablehnung beendet den Vorschlag sofort (meta_changes.status = 'rejected');
-- hier stehen nur Bestätigungen. Der Vorschlag wird übernommen, sobald jede Schule mit Exemplaren des Titels bestätigt hat.
CREATE TABLE IF NOT EXISTS meta_change_votes (
    change_id    bigint      NOT NULL REFERENCES meta_changes(id) ON DELETE CASCADE,
    tenant_id    text        NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    decided_by   text        NOT NULL,
    decided_name text,
    decided_at   timestamptz NOT NULL DEFAULT now(),
    note         text        CHECK (length(note) <= 500),
    by_admin     boolean     NOT NULL DEFAULT false,                -- true = die Schulträger-Administration hat für die Schule bestätigt
    PRIMARY KEY (change_id, tenant_id)
);

DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 15) THEN
        IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'meta_changes_origin_chk') THEN
            ALTER TABLE meta_changes ADD CONSTRAINT meta_changes_origin_chk CHECK (origin IN ('edit', 'sync') AND (origin = 'sync' OR tenant_id IS NOT NULL));
        END IF;
        INSERT INTO schema_version (version) VALUES (15);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 16 (LeihMa 16.0.0): Erscheinungsbild je Schule (Akzentfarbe, Logo); Schlagwörter als Liste (siehe meta_records.subject_keys oben)
-- ===========================================================================
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS brand_color text;
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'tenants_brand_color_chk') THEN
        ALTER TABLE tenants ADD CONSTRAINT tenants_brand_color_chk CHECK (brand_color IS NULL OR brand_color ~ '^#[0-9a-f]{6}$');
    END IF;
END
$mig$;

-- Logo einer Schule (vom Schulträger hochgeladen): PNG, JPEG, WebP oder GIF, höchstens 256 KB. Keine SVG-Dateien (könnten Skripte enthalten).
CREATE TABLE IF NOT EXISTS tenant_logos (
    tenant_id    text        PRIMARY KEY REFERENCES tenants(id) ON DELETE CASCADE,
    content_type text        NOT NULL CHECK (content_type IN ('image/jpeg', 'image/png', 'image/webp', 'image/gif')),
    sha256       text        NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    data         bytea       NOT NULL CHECK (octet_length(data) BETWEEN 1 AND 262144),
    width        integer     NOT NULL,
    height       integer     NOT NULL,
    updated_at   timestamptz NOT NULL DEFAULT now(),
    updated_by   text
);

INSERT INTO schema_version (version) VALUES (16) ON CONFLICT DO NOTHING;

-- ===========================================================================
-- Version 17 (LeihMa 16.1.0): Altersstufen je Schule für die altersgerechte Darstellung
--   gs = Grundschule (Klasse 1–6), os = Oberschule / Sekundarstufe I (Klasse 7–10), gy = gymnasiale Oberstufe / Sekundarstufe II (Klasse 11–13)
--   Leer = keine Festlegung (Standarddarstellung). Mehrere Stufen sind möglich (z. B. Gesamtschule, Gymnasium mit Sek. I und II).
-- ===========================================================================
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS age_groups text[] NOT NULL DEFAULT '{}';
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'tenants_age_groups_chk') THEN
        ALTER TABLE tenants ADD CONSTRAINT tenants_age_groups_chk CHECK (age_groups <@ ARRAY['gs', 'os', 'gy']::text[]);
    END IF;
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 17) THEN
        -- Die Schlagwortliste lässt seit 17 Codes aus Verlagsdaten weg; berechnete Spalten werden nur beim Ändern der Zeile neu berechnet
        UPDATE meta_records SET subjects = subjects WHERE subjects ~ '(^|[;,])\s*\(' OR subjects ~ '(^|[;,])\s*[0-9 .:/-]+\s*($|[;,])';
        INSERT INTO schema_version (version) VALUES (17);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 18 (S.A.M. 16.3.0): Grundarten ohne „eingebaut“, Leihfrist je Grundart, Grundarten nur für den Schulträger
--   item_kinds.loan_days     Leihfrist der Grundart (jetzt für ALLE Grundarten, NOT NULL)
--   tenant_kind_days         abweichende Leihfrist einer Schule für eine Grundart (ersetzt tenants.loan_days_book/_tablet/_equipment;
--                            die drei Spalten bleiben unbenutzt stehen, damit eine Rückkehr zur Vorversion möglich ist)
--   item_kinds.carrier_only  true = Medien dieser Grundart legt nur der Schulträger an (z. B. Tablets per Excel-Import); die Schulen
--                            bearbeiten und verleihen sie, legen aber keine neuen an und ändern keine Medien in diese Grundart um
--   Reihenfolge der Leihfrist: Kategorie der Schule > Abweichung der Schule für die Grundart > Grundart
-- ===========================================================================
ALTER TABLE item_kinds ADD COLUMN IF NOT EXISTS carrier_only boolean NOT NULL DEFAULT false;
CREATE TABLE IF NOT EXISTS tenant_kind_days (
    tenant_id  text        NOT NULL REFERENCES tenants (id) ON DELETE CASCADE,
    kind_key   text        NOT NULL REFERENCES item_kinds (key) ON DELETE CASCADE,
    loan_days  integer     NOT NULL CHECK (loan_days BETWEEN 1 AND 365),
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by text,
    PRIMARY KEY (tenant_id, kind_key)
);
DO $mig$
DECLARE d_book integer; d_tab integer; d_eq integer;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 18) THEN
        -- Leihfrist der Grundart = häufigster Wert der Schulen; Schulen mit anderem Wert behalten ihn als Abweichung
        SELECT mode() WITHIN GROUP (ORDER BY loan_days_book), mode() WITHIN GROUP (ORDER BY loan_days_tablet), mode() WITHIN GROUP (ORDER BY loan_days_equipment)
          INTO d_book, d_tab, d_eq FROM tenants;
        d_book := coalesce(d_book, 28); d_tab := coalesce(d_tab, 7); d_eq := coalesce(d_eq, 14);
        INSERT INTO tenant_kind_days (tenant_id, kind_key, loan_days, updated_by)
        SELECT t.id, k.key, v.days, 'schema-18'
        FROM tenants t
        CROSS JOIN item_kinds k
        CROSS JOIN LATERAL (SELECT CASE WHEN k.key IN ('book', 'magazine', 'cd') THEN t.loan_days_book
                                        WHEN k.key = 'tablet' THEN t.loan_days_tablet
                                        ELSE t.loan_days_equipment END AS days,
                                   CASE WHEN k.key IN ('book', 'magazine', 'cd') THEN d_book
                                        WHEN k.key = 'tablet' THEN d_tab
                                        ELSE d_eq END AS base) v
        WHERE k.loan_days IS NULL AND v.days <> v.base
        ON CONFLICT (tenant_id, kind_key) DO NOTHING;
        UPDATE item_kinds SET loan_days = d_book WHERE loan_days IS NULL AND key IN ('book', 'magazine', 'cd');
        UPDATE item_kinds SET loan_days = d_tab  WHERE loan_days IS NULL AND key = 'tablet';
        UPDATE item_kinds SET loan_days = d_eq   WHERE loan_days IS NULL;   -- Arbeitsmittel und eigene Arten ohne Frist (galt bisher: Frist der Arbeitsmittel)
        UPDATE item_kinds SET builtin = false, updated_at = now(), updated_by = 'schema-18' WHERE builtin;
        -- Tablets kommen per Excel-Import des Schulträgers (nicht aus dem AD, nicht von den Schulen angelegt); änderbar unter „Grundarten“
        UPDATE item_kinds SET carrier_only = true WHERE key = 'tablet';
        INSERT INTO schema_version (version) VALUES (18);
    END IF;
END
$mig$;
ALTER TABLE item_kinds ALTER COLUMN loan_days SET NOT NULL;

-- Version 19: Einstellungen aus der Oberfläche (Seiten „Einstellungen“ und „Datenquellen“) liegen in der Datenbank. Sie überschreiben die Konfigurationsdatei.
-- Schlüssel = Pfad in der Konfiguration (z. B. Mail.Host), Wert = JSON. Direkt eingetragene API-Schlüssel stehen getrennt in app_secrets; diese Tabelle
-- gehört NICHT zur Sicherung (siehe lib/Backup.ps1), damit Schlüssel nicht in Sicherungsdateien landen. Ein leerer Wert in app_secrets heißt
-- „ausdrücklich leer“ (überschreibt einen Schlüssel aus der Konfigurationsdatei); ohne Zeile gilt die Konfigurationsdatei.
CREATE TABLE IF NOT EXISTS app_settings (
    key        text        PRIMARY KEY CHECK (key ~ '^[A-Za-z][A-Za-z0-9.]{0,119}$'),
    value      jsonb       NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by text
);
CREATE TABLE IF NOT EXISTS app_secrets (
    key        text        PRIMARY KEY CHECK (key ~ '^[A-Za-z][A-Za-z0-9.]{0,119}$'),
    value      text        NOT NULL CHECK (length(value) <= 500),
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by text
);

-- Die Brave-Bildersuche gibt es nicht mehr: gespeicherte Einstellungen und Schlüssel dazu entfernen (idempotent). Ein verbliebener Eintrag
-- „brave“ in den Bildquellen ließe sonst das Speichern dieser Liste in der Oberfläche scheitern („unbekannter Eintrag“).
DELETE FROM app_settings WHERE key LIKE 'Library.Metadata.Images.Brave.%';
DELETE FROM app_secrets WHERE key LIKE 'Library.Metadata.Images.Brave.%';
UPDATE app_settings SET value = value - 'brave' WHERE key = 'Library.Metadata.Images.Providers' AND jsonb_typeof(value) = 'array' AND value ? 'brave';
UPDATE app_settings SET value = value - 'api.search.brave.com' WHERE key = 'Library.Metadata.HostDelaysMs' AND jsonb_typeof(value) = 'object' AND value ? 'api.search.brave.com';
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 19) THEN
        INSERT INTO schema_version (version) VALUES (19);
    END IF;
END
$mig$;

-- Version 20: Stöbern ohne Anmeldung im Netz der Schule.
--   tenants.guest_subnets  Netze der Schule (vom Schulträger eingetragen, normalisiert: 10.20.0.0/16). Wer von einer Adresse darin kommt, ist „Gast“ dieser Schule.
--   tenants.guest_browse   vom Bibliotheksadmin der Schule ein- oder ausgeschaltet (ohne Haken gilt die Funktion nicht, auch wenn Netze eingetragen sind).
--   item_groups.guest_browse  Medien dieser Gruppe (Bücher, Zeitschriften, CDs) sehen Gäste beim Stöbern. Ohne markierte Gruppe sehen Gäste nichts.
-- Gäste lesen nur (Stöbern, Titelseite, Titelbilder, Logo der Schule) und nur in ihrer Schule; Vormerken und alles andere verlangt eine Anmeldung.
ALTER TABLE tenants     ADD COLUMN IF NOT EXISTS guest_subnets cidr[]  NOT NULL DEFAULT '{}';
ALTER TABLE tenants     ADD COLUMN IF NOT EXISTS guest_browse  boolean NOT NULL DEFAULT false;
ALTER TABLE item_groups ADD COLUMN IF NOT EXISTS guest_browse  boolean NOT NULL DEFAULT false;
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'tenants_guest_subnets_check') THEN
        ALTER TABLE tenants ADD CONSTRAINT tenants_guest_subnets_check CHECK (cardinality(guest_subnets) <= 20);
    END IF;
END
$mig$;
CREATE INDEX IF NOT EXISTS item_groups_guest ON item_groups (tenant_id) WHERE guest_browse;

-- IPv4-Adressen, die als IPv6 ankommen (::ffff:10.20.1.5, Dual-Stack-Socket), als IPv4 behandeln; Präfix und Zonenangabe entfallen.
CREATE OR REPLACE FUNCTION bib_plain_ip(p_ip inet) RETURNS inet LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE WHEN family(p_ip) = 6 AND p_ip <<= '::ffff:0.0.0.0/96'::inet
                THEN '0.0.0.0'::inet + (host(p_ip)::inet - '::ffff:0.0.0.0'::inet)
                ELSE host(p_ip)::inet END
$$;

-- Schule, deren Gast die Adresse ist: aktiv, vom Bibliotheksadmin eingeschaltet, Adresse in einem ihrer Netze. Bei mehreren Treffern (die Anwendung
-- verhindert überschneidende Netze, alte Daten könnten sie dennoch enthalten) gewinnt das engste Netz. Ohne Treffer NULL.
CREATE OR REPLACE FUNCTION bib_guest_tenant(p_ip inet) RETURNS text LANGUAGE sql STABLE AS $$
    SELECT t.id
    FROM tenants t, unnest(t.guest_subnets) AS n(net)
    WHERE t.active AND t.guest_browse AND bib_plain_ip(p_ip) <<= n.net
    ORDER BY masklen(n.net) DESC, t.id
    LIMIT 1
$$;

-- Eingabe eines Netzes prüfen und normalisieren: '10.20.5.1/16' -> 10.20.0.0/16, '10.20.5.1' -> 10.20.5.1/32. Ungültig -> NULL (statt Fehler).
CREATE OR REPLACE FUNCTION bib_try_cidr(p text) RETURNS cidr LANGUAGE plpgsql IMMUTABLE AS $$
BEGIN
    IF p IS NULL OR length(p) > 50 OR p !~ '^[0-9A-Fa-f:.]{2,45}(/[0-9]{1,3})?$' THEN RETURN NULL; END IF;
    RETURN network(p::inet);
EXCEPTION WHEN others THEN
    RETURN NULL;
END
$$;

DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 20) THEN
        INSERT INTO schema_version (version) VALUES (20);
    END IF;
END
$mig$;

-- Version 21 (Anwendung 17.0.0):
--   item_groups.visible   „Sichtbar“. false = reine Funktionsgruppe: ihre Medien erscheinen weder im Stöbern noch im Katalog, und die Gruppe wird im Bestand nicht
--                         angezeigt (Gruppen & Sets zeigt sie weiter, mit Kennzeichen). Vorhandene Gruppen bleiben sichtbar.
--   AD-Abgleich der Geräte entfällt: Medien, die bisher mit einem Computerobjekt verknüpft waren, werden gewöhnliche Medien (items.ad_* wird einmalig geleert;
--   die Spalten, device_prefixes, device_types und device_sync_state bleiben als ungenutzte Altlast bestehen, weil frühere Schritte dieser Datei sie voraussetzen).
--   Von Hand ausgesonderte oder automatisch ausgesonderte Geräte bleiben ausgesondert.
ALTER TABLE item_groups ADD COLUMN IF NOT EXISTS visible boolean NOT NULL DEFAULT true;
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 21) THEN
        UPDATE items SET ad_name = NULL, ad_dn = NULL, ad_data = NULL, ad_last_sync = NULL, ad_missing_since = NULL, ad_auto_retired = false
         WHERE ad_name IS NOT NULL OR ad_dn IS NOT NULL OR ad_data IS NOT NULL OR ad_missing_since IS NOT NULL OR ad_auto_retired;
        DELETE FROM device_prefixes;
        DELETE FROM device_sync_state;
        -- Hinweis „Schulen in Brandenburg an der Havel“ entfällt (war Vorgabe des Untertitels)
        DELETE FROM app_settings WHERE key = 'Branding.Subtitle' AND value = to_jsonb('Schulen in Brandenburg an der Havel'::text);
        INSERT INTO schema_version (version) VALUES (21);
    END IF;
END
$mig$;

-- Version 22 (Anwendung 17.1.0): temporäres Einrichtungskonto
--   Nach einer Erstinstallation (leere Datenbank) legt der Installer ein lokales Konto „einrichtung“ an, mit dem die Schulträger-Administration die
--   erstmalige Einrichtung vornimmt (AD-Anbindung, Schulen, echte Administratoren), bevor sich ein AD-Konto anmelden kann. Es gibt höchstens EINE Zeile.
--   state  'open'    Konto nutzbar (bis expires_at); password_hash = PBKDF2-SHA256 (nie Klartext); must_change = Kennwortwechsel bei der nächsten Anmeldung
--          'closed'  abgeschlossen (erste Anmeldung eines anderen Schulträger-Admins oder „Einrichtung abschließen“); Kennwort-Hash gelöscht
--          'skipped' bestehende Installation beim Update auf Schema 22: hier entsteht nie ein Einrichtungskonto
--   Die Zeile bleibt nach dem Abschließen stehen: Sie verhindert, dass ein späterer Installer-Lauf (Update) das Konto erneut anlegt.
CREATE TABLE IF NOT EXISTS setup_account (
    id            smallint    PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    sam           text        NOT NULL CHECK (sam = lower(sam) AND length(sam) BETWEEN 1 AND 64),
    state         text        NOT NULL CHECK (state IN ('open', 'closed', 'skipped')),
    password_hash text        CHECK (password_hash IS NULL OR length(password_hash) <= 300),
    must_change   boolean     NOT NULL DEFAULT true,
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz,
    last_login    timestamptz,
    closed_at     timestamptz,
    closed_by     text,
    closed_reason text,
    CHECK (state = 'open' OR password_hash IS NULL),
    CHECK (state <> 'open' OR (password_hash IS NOT NULL AND expires_at IS NOT NULL))
);
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 22) THEN
        -- Bestehende Installation (Schulen, Benutzer oder Admin-Zuordnungen vorhanden): dauerhaft kein Einrichtungskonto
        IF NOT EXISTS (SELECT 1 FROM setup_account)
           AND (EXISTS (SELECT 1 FROM tenants) OR EXISTS (SELECT 1 FROM users) OR EXISTS (SELECT 1 FROM admin_grants)) THEN
            INSERT INTO setup_account (sam, state, closed_at, closed_by, closed_reason)
            VALUES ('einrichtung', 'skipped', now(), 'schema.sql', 'Bestehende Installation (Update auf Schema 22)');
        END IF;
        INSERT INTO schema_version (version) VALUES (22);
    END IF;
END
$mig$;

-- Version 23 (Anwendung 18.0.0): lokale Benutzerkonten, Testmodus entfernt
--   local_accounts  Konten, die die Schulträger-Administration in der Oberfläche anlegt (Schulträger → Benutzerkonten), zusätzlich zum oder ohne AD.
--                   Anzeigename, Mail und Schule stehen wie bei AD-Konten in users (dn bleibt leer); hier stehen Rolle, Kennwort-Hash und Sperre.
--     role          'user' (Schülerin/Schüler, Nutzer), 'teacher' (Lehrkraft), 'admin' (Schulträger-Administration; Schule optional)
--     password_hash PBKDF2-SHA256 im Format pbkdf2-sha256$<Iterationen>$<Salz>$<Hash> (nie Klartext); NULL = kein Kennwort (Anmeldung unmöglich)
--     must_change   Kennwortwechsel bei der nächsten Anmeldung; locked = gesperrt (keine Anmeldung, users.enabled = false)
--   Den Testmodus (Auth.Mode = "Test" mit Testbenutzern in app_settings) gibt es nicht mehr. Die Umstellung vorhandener Einträge (Testbenutzer werden
--   lokale Konten) macht die Anwendung beim Start (lib/LocalAccounts.ps1, Invoke-LegacyTestModeMigration), weil das Kennwort-Hashing dort liegt.
--   Dieser Schritt ändert keine vorhandenen Daten.
CREATE TABLE IF NOT EXISTS local_accounts (
    sam                 text        PRIMARY KEY REFERENCES users(sam) ON DELETE CASCADE
                                    CHECK (sam = lower(sam) AND sam ~ '^[a-z0-9][a-z0-9._-]{1,63}$'),
    role                text        NOT NULL CHECK (role IN ('user', 'teacher', 'admin')),
    tenant_id           text        REFERENCES tenants(id),
    password_hash       text        CHECK (password_hash IS NULL OR length(password_hash) <= 300),
    must_change         boolean     NOT NULL DEFAULT true,
    locked              boolean     NOT NULL DEFAULT false,
    created_at          timestamptz NOT NULL DEFAULT now(),
    created_by          text        NOT NULL DEFAULT '',
    updated_at          timestamptz NOT NULL DEFAULT now(),
    updated_by          text        NOT NULL DEFAULT '',
    password_changed_at timestamptz,
    last_login          timestamptz,
    CHECK (role = 'admin' OR tenant_id IS NOT NULL)
);
CREATE INDEX IF NOT EXISTS local_accounts_tenant ON local_accounts (tenant_id);
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 23) THEN
        INSERT INTO schema_version (version) VALUES (23);
    END IF;
END
$mig$;

-- Version 24 (Anwendung 19.0.0, Rescue-Modus): Notfallzugang der Schulträger-Administration
--   rescue_access   höchstens eine Zeile (id = 1). Die Serveradministration schaltet den Notfallzugang auf dem Server mit
--                   Start-Bibliothek.ps1 -RescueMode ein (lib/Rescue.ps1). Dann kann sich die Schulträger-Administration mit dem Konto „notfall“ und
--                   einem zufälligen Notfallcode anmelden, auch wenn das Active Directory nicht erreichbar oder falsch eingestellt ist.
--     state         'active' (eingeschaltet) oder 'ended' (beendet: abgelaufen, von Hand, durch zu viele Fehlversuche)
--     activation    zufällige Kennung jeder Einschaltung; Sitzungen einer früheren Einschaltung gelten damit nicht mehr
--     password_hash PBKDF2-SHA256 des Notfallcodes (nie Klartext); beim Beenden gelöscht
--     allow_from    Netze, aus denen die Anmeldung erlaubt ist (Prüfung mit der Adresse aus Get-ClientIp)
--     expires_at    automatisches Ende (höchstens 24 Stunden nach dem Einschalten)
--     failures      Fehlversuche dieser Einschaltung; ab der Grenze in lib/Rescue.ps1 wird der Zugang beendet
--   Den Verlauf (Einschalten, Anmeldungen, Fehlversuche, Ende) hält audit_log fest (Aktionen rescue.*).
--   Dieser Schritt ändert keine vorhandenen Daten.
CREATE TABLE IF NOT EXISTS rescue_access (
    id            integer     PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    sam           text        NOT NULL DEFAULT 'notfall',
    state         text        NOT NULL CHECK (state IN ('active', 'ended')),
    activation    text        NOT NULL,
    password_hash text        CHECK (password_hash IS NULL OR length(password_hash) <= 300),
    allow_from    cidr[]      NOT NULL DEFAULT '{}',
    reason        text        NOT NULL DEFAULT '' CHECK (length(reason) <= 500),
    started_at    timestamptz NOT NULL DEFAULT now(),
    started_by    text        NOT NULL DEFAULT '',
    expires_at    timestamptz NOT NULL,
    failures      integer     NOT NULL DEFAULT 0,
    logins        integer     NOT NULL DEFAULT 0,
    last_login    timestamptz,
    last_login_ip text,
    ended_at      timestamptz,
    ended_by      text,
    ended_reason  text,
    CHECK (state = 'ended' OR password_hash IS NOT NULL)
);
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 24) THEN
        INSERT INTO schema_version (version) VALUES (24);
    END IF;
END
$mig$;

-- Version 25 (Anwendung 19.0.0, mehrere Domänencontroller / Fail-Over):
--   Die Serverliste steht wie alle Einstellungen in app_settings (Schlüssel Auth.Ad.Servers, ConnectTimeoutSeconds, FailoverHoldSeconds) – dafür ist keine
--   Tabellenänderung nötig; ein vorhandener Auth.Ad.Host gilt unverändert weiter (die Anwendung übernimmt ihn als Liste mit einem Eintrag).
--   Ausfälle und Wechsel der Domänencontroller stehen im Protokoll (audit_log, Aktionen ad.server.down/up/switch/test/reset). Dieser Index macht die
--   Ereignisanzeige unter Einstellungen → Active Directory auch bei großem Protokoll schnell. Dieser Schritt ändert keine vorhandenen Daten.
CREATE INDEX IF NOT EXISTS audit_ad_server ON audit_log (ts DESC) WHERE action LIKE 'ad.server.%';
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 25) THEN
        INSERT INTO schema_version (version) VALUES (25);
    END IF;
END
$mig$;

-- ===========================================================================
-- Version 26 (Anwendung 19.0.0, Datensicherung je Schule mit Revisionen)
-- ===========================================================================
--   Gesamtsicherung (pg_dump, wie bisher) für den Schulträger und zusätzlich Sicherungen je Schule (Mandant) als „Revisionen“.
--   backup_settings   + keep_days          Gesamtsicherungen älter als n Tage löschen (0 = nur nach Anzahl)
--                     + tenant_keep_count  Voreinstellung Aufbewahrung je Schule: Anzahl Revisionen (gilt, solange die Schule keinen eigenen Wert hat)
--                     + tenant_keep_days   Voreinstellung Aufbewahrung je Schule: Alter in Tagen (0 = nur nach Anzahl)
--                     + tenant_with_full   bei jeder Gesamtsicherung zusätzlich jede aktive Schule einzeln sichern
--   backup_tenant_settings  Zeitplan und Aufbewahrung je Schule (keine Zeile = kein eigener Zeitplan); keep_* NULL = Voreinstellung des Schulträgers
--   backup_runs       + scope ('all' | 'tenant'), tenant_id (ohne Fremdschlüssel: der Verlauf bleibt auch nach Löschen einer Schule lesbar),
--                       operation ('backup' | 'restore' | 'preview'), description (Beschreibung/Anlass), checksum (SHA-256 der Revision)
--                     kind zusätzlich 'pre-restore' (automatisch vor einer Wiederherstellung)
--   Dieser Schritt ändert keine vorhandenen Daten.
ALTER TABLE backup_settings ADD COLUMN IF NOT EXISTS keep_days         integer NOT NULL DEFAULT 0;
ALTER TABLE backup_settings ADD COLUMN IF NOT EXISTS tenant_keep_count integer NOT NULL DEFAULT 14;
ALTER TABLE backup_settings ADD COLUMN IF NOT EXISTS tenant_keep_days  integer NOT NULL DEFAULT 0;
ALTER TABLE backup_settings ADD COLUMN IF NOT EXISTS tenant_with_full  boolean NOT NULL DEFAULT false;

CREATE TABLE IF NOT EXISTS backup_tenant_settings (
    tenant_id      text        PRIMARY KEY REFERENCES tenants(id) ON DELETE CASCADE,
    enabled        boolean     NOT NULL DEFAULT false,
    mode           text        NOT NULL DEFAULT 'daily' CHECK (mode IN ('hours', 'daily', 'weekly')),
    every_hours    integer     NOT NULL DEFAULT 24 CHECK (every_hours BETWEEN 1 AND 168),
    at_time        text        NOT NULL DEFAULT '03:00' CHECK (at_time ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'),
    weekday        smallint    NOT NULL DEFAULT 1 CHECK (weekday BETWEEN 1 AND 7),
    keep_count     integer     CHECK (keep_count IS NULL OR keep_count BETWEEN 1 AND 365),
    keep_days      integer     CHECK (keep_days IS NULL OR keep_days BETWEEN 0 AND 3650),
    contents       text        NOT NULL DEFAULT 'catalog,loans,images,audit' CHECK (length(contents) <= 200),
    schedule_since timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    updated_by     text
);

ALTER TABLE backup_runs ADD COLUMN IF NOT EXISTS scope       text NOT NULL DEFAULT 'all';
ALTER TABLE backup_runs ADD COLUMN IF NOT EXISTS tenant_id   text;
ALTER TABLE backup_runs ADD COLUMN IF NOT EXISTS operation   text NOT NULL DEFAULT 'backup';
ALTER TABLE backup_runs ADD COLUMN IF NOT EXISTS description text NOT NULL DEFAULT '';
ALTER TABLE backup_runs ADD COLUMN IF NOT EXISTS checksum    text;
CREATE INDEX IF NOT EXISTS backup_runs_tenant ON backup_runs (tenant_id, started_at DESC) WHERE tenant_id IS NOT NULL;
DO $mig$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_version WHERE version = 26) THEN
        ALTER TABLE backup_runs DROP CONSTRAINT IF EXISTS backup_runs_kind_check;
        ALTER TABLE backup_runs DROP CONSTRAINT IF EXISTS backup_runs_kind_chk;
        ALTER TABLE backup_runs ADD CONSTRAINT backup_runs_kind_chk CHECK (kind IN ('auto', 'manual', 'pre-restore'));
        ALTER TABLE backup_runs DROP CONSTRAINT IF EXISTS backup_runs_scope_chk;
        ALTER TABLE backup_runs ADD CONSTRAINT backup_runs_scope_chk CHECK ((scope = 'all' AND tenant_id IS NULL) OR (scope = 'tenant' AND tenant_id IS NOT NULL));
        ALTER TABLE backup_runs DROP CONSTRAINT IF EXISTS backup_runs_operation_chk;
        ALTER TABLE backup_runs ADD CONSTRAINT backup_runs_operation_chk CHECK (operation IN ('backup', 'restore', 'preview'));
        ALTER TABLE backup_settings DROP CONSTRAINT IF EXISTS backup_settings_keep_days_chk;
        ALTER TABLE backup_settings ADD CONSTRAINT backup_settings_keep_days_chk CHECK (keep_days BETWEEN 0 AND 3650 AND tenant_keep_days BETWEEN 0 AND 3650 AND tenant_keep_count BETWEEN 1 AND 365);
        INSERT INTO schema_version (version) VALUES (26);
    END IF;
END
$mig$;

-- Suchpfad der bib_*-Funktionen festlegen. Berechnete Spalten (meta_records, items, users) rufen sie ohne Schema-Angabe auf; pg_restore (Wiederherstellung
-- einer Sicherung) arbeitet aber mit leerem Suchpfad und scheiterte dort mit „function bib_isbn13_ok(text) does not exist“. Ab PostgreSQL 17 gilt das auch
-- für VACUUM/ANALYZE/REINDEX. Das Schema legt die Funktionen bei jedem Lauf neu an (CREATE OR REPLACE setzt die Einstellung zurück), darum steht dies hier am Ende.
DO $fix$
DECLARE f record;
BEGIN
    FOR f IN SELECT p.oid::regprocedure AS sig FROM pg_proc p WHERE p.pronamespace = 'public'::regnamespace AND p.proname LIKE 'bib\_%' LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path = pg_catalog, public', f.sig);
    END LOOP;
END $fix$;

COMMIT;
