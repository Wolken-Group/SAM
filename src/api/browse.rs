//! API: Stöbern (virtuelle Bibliothek), portiert aus Api.Browse.ps1.
//!
//! Zugang: alle angemeldeten Personen und, im Schulnetz und wenn eingeschaltet, Gäste ohne Anmeldung. Gäste sehen nur Medien aus
//! Gruppen mit „Im Stöbern ohne Anmeldung zeigen“ der eigenen Schule (siehe `auth::guest`).
//! Bücher, Zeitschriften und CDs erscheinen als Regale, Themen und Suchergebnisse mit Filtern. Mehrere Exemplare desselben Werks
//! (`work_key`) werden zu einem Eintrag zusammengefasst (Anzahl Exemplare / davon verfügbar). Entleiher-Daten werden nie geliefert.
//!
//! * `GET /api/browse`: Startseite mit Regalen (Neu, Beliebt, Zufallsfund, Themen), Themen, Kategorien und Zahlen je Grundart
//! * `GET /api/browse/search`: Ergebnisliste mit Filtern, Sortierung und Facetten (Grundart, Thema, Kategorie, Sprache, Schule)
//! * `GET /api/browse/suggest?q=`: Vorschläge beim Tippen (Titel, Autorinnen/Autoren, Themen)
//! * `GET /api/browse/similar/{inv}`: ähnliche Titel (gemeinsame Schlagwörter, gleiche Reihe, gleiche Person)
//!
//! Suche: Jedes Suchwort muss in Titel, Person, Schlagwörtern, Reihe, Verlag, ISBN/ISSN/EAN, Kategorie, Inventarnummer oder
//! Klappentext vorkommen. Bei der Sortierung „Relevanz“ stehen Treffer in Titel, Person, Schlagwörtern und Reihe vorn.

use crate::api::public::get_scope_params;
use crate::auth::guest::get_guest_item_sql;
use crate::config::cfg_b;
use crate::db::{merge_params, Params, Row, P};
use crate::error::ApiResult;
use crate::http::{Reply, Req};
use crate::state::cfg;
use crate::util::*;
use serde_json::{json, Value};

const BROWSE_TYPES: &[&str] = &["book", "magazine", "cd"];
const BROWSE_SORTS: &[&str] = &["relevance", "title", "new", "popular", "year", "random"];

const BROWSE_COLS: &str = "w.inv_no, w.tenant_id, t.short_name AS tenant_name, w.item_type, w.title, w.creator, w.category, w.pub_year, \
w.language, w.blurb, w.cover_id, w.copies, w.available_copies, w.loanable_copies, w.schools";

/// Länge wie `[string].Length` in .NET (UTF-16-Einheiten)
fn net_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `Substring(0, n)` in .NET-Zählung; trennt kein Ersatzzeichenpaar auf
fn net_left(s: &str, n: usize) -> String {
    let mut used = 0usize;
    let mut out = String::new();
    for c in s.chars() {
        let w = c.len_utf16();
        if used + w > n {
            break;
        }
        used += w;
        out.push(c);
    }
    out
}

/// Maskiert `\`, `%` und `_` für LIKE
fn like_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Get-BrowseTerms: höchstens 8 Suchwörter zu je höchstens 60 Zeichen, in Kleinbuchstaben und für LIKE maskiert
pub fn get_browse_terms(query: &str) -> Vec<String> {
    let mut terms = Vec::new();
    for t in rx(r"\s+").split(query) {
        if t.is_empty() {
            continue;
        }
        if terms.len() >= 8 {
            break;
        }
        terms.push(like_escape(&net_left(t, 60).to_lowercase()));
    }
    terms
}

/// Ergebnis von Get-BrowseFilter
#[derive(Debug, Clone)]
pub struct BrowseFilter {
    pub sql: String,
    pub rank_sql: String,
    pub params: Params,
    pub avail: bool,
    pub has_query: bool,
    pub scope_all: bool,
}

/// Get-BrowseFilter: Filter aus der Anfrage. Unbekannte Werte werden ignoriert, zu lange abgewiesen.
pub fn get_browse_filter(req: &Req) -> ApiResult<BrowseFilter> {
    let cross = cfg_b(&cfg(), "Library.CrossTenantCatalog");
    let scope = get_scope_params(req, "", cross);
    let mut p = scope.params();

    // Schule: Schulträger und (bei schulübergreifendem Katalog) alle anderen dürfen auf eine Schule eingrenzen
    let mut school = req.qs("school");
    if !school.is_empty() && !imatch(&school, r"^[a-z0-9][a-z0-9-]{1,38}$") {
        school.clear();
    }
    if !scope.all {
        school.clear();
    }
    p.push(("school".into(), P::from(school)));
    p.push(("type".into(), P::from(get_query_choice(req.q("type").as_deref(), BROWSE_TYPES))));

    for (key, name, max, lower) in [("category", "category", 100, false), ("subject", "subject", 80, true), ("lang", "lang", 40, true), ("creator", "creator", 200, true)] {
        let mut v = req.qs(key).trim().to_string();
        if net_len(&v) > max {
            stop_api!(400, "Ungültiger Filter.");
        }
        if lower {
            v = v.to_lowercase();
        }
        p.push((name.into(), P::from(v)));
    }
    for k in ["yearFrom", "yearTo"] {
        let mut v = req.qs(k);
        if !imatch(&v, r"^[0-9]{4}$") {
            v.clear();
        }
        p.push((k.into(), P::from(v)));
    }
    let avail = req.qs("available") == "1";

    let mut sql = String::from(
        "  AND (@school = '' OR i.tenant_id = @school)
  AND (@type = '' OR i.item_type = @type)
  AND (@category = '' OR i.category = @category)
  AND (@subject = '' OR @subject = ANY(i.subject_keys))
  AND (@lang = '' OR lower(coalesce(i.language, '')) = @lang)
  AND (@yearFrom = '' OR i.pub_year >= @yearFrom)
  AND (@yearTo = '' OR i.pub_year <= @yearTo)
  AND (@creator = '' OR lower(coalesce(i.creator, '')) = @creator)
",
    );
    // Gäste (ohne Anmeldung im Schulnetz): nur Medien aus Gruppen mit „Im Stöbern ohne Anmeldung zeigen“
    sql.push_str(&get_guest_item_sql(req, "i"));

    // Suchwörter: im Suchtext oder im Klappentext; Rangfolge nach Fundstelle
    let terms = get_browse_terms(&req.qs("q"));
    let mut rank: Vec<String> = Vec::new();
    for (n, term) in terms.iter().enumerate() {
        let name = format!("q{n}");
        p.push((name.clone(), P::from(term.clone())));
        let like = format!("'%' || @{name} || '%'");
        sql.push_str(&format!("  AND (i.search_text LIKE {like} OR lower(coalesce(i.description, '')) LIKE {like})\n"));
        rank.push(format!(
            "(CASE WHEN lower(i.title) LIKE {like} THEN 4 ELSE 0 END + CASE WHEN lower(coalesce(i.creator, '')) LIKE {like} THEN 3 ELSE 0 END + CASE WHEN lower(coalesce(i.subjects, '')) LIKE {like} THEN 3 ELSE 0 END + CASE WHEN lower(coalesce(i.series, '')) LIKE {like} THEN 2 ELSE 0 END)"
        ));
    }
    let mut rank_sql = String::from("0");
    if !terms.is_empty() {
        p.push(("qall".into(), P::from(terms.join(" "))));
        rank_sql = rank.join(" + ") + " + CASE WHEN lower(i.title) LIKE @qall || '%' THEN 6 ELSE 0 END";
    }
    Ok(BrowseFilter { sql, rank_sql, params: p, avail, has_query: !terms.is_empty(), scope_all: scope.all })
}

/// Get-BrowseWorksSql: Werke (zusammengefasste Exemplare) als WITH-Abfrage; danach steht `works` zur Verfügung.
/// `popular`: Ausleihen der letzten 180 Tage mitzählen.
pub fn get_browse_works_sql(filter: &BrowseFilter, popular: bool) -> String {
    let (pop_join, pop_sel) = if popular {
        (
            "LEFT JOIN (
    SELECT pi.work_key AS wk, count(*) AS n
    FROM loans pl JOIN item_full pi ON pi.inv_no = pl.inv_no
    WHERE pl.loan_date >= now() - interval '180 days' AND (@scopeAll OR pi.tenant_id = @scopeTenant)
    GROUP BY pi.work_key
) pp ON pp.wk = i.work_key",
            "coalesce(pp.n, 0)",
        )
    } else {
        ("", "0")
    };
    let avail_sql = if filter.avail { "WHERE w0.available_copies > 0" } else { "" };
    format!(
        "WITH base AS (
    SELECT i.inv_no, i.tenant_id, i.item_type, i.title, i.creator, i.category, i.cover_id, i.work_key, i.created_at, i.pub_year, i.language,
           i.series, i.subjects, left(coalesce(i.description, ''), 260) AS blurb, i.loanable, (l.id IS NULL AND i.loanable) AS available,
           {pop_sel} AS pop_n, ({rank}) AS rank
    FROM item_full i
    LEFT JOIN loans l ON l.inv_no = i.inv_no AND l.return_date IS NULL
    {pop_join}
    WHERE i.status = 'active' AND i.item_type IN ('book', 'magazine', 'cd')
      AND (@scopeAll OR i.tenant_id = @scopeTenant)
{filter_sql}
),
b2 AS (
    -- Rang der Schule innerhalb des Werks: das Maximum ist die Zahl der Schulen (DISTINCT gibt es in Fensterfunktionen nicht)
    SELECT base.*, dense_rank() OVER (PARTITION BY work_key ORDER BY tenant_id) AS trank FROM base
),
w0 AS (
    SELECT DISTINCT ON (work_key)
           inv_no, tenant_id, item_type, title, creator, category, pub_year, language, series, subjects, blurb, work_key,
           max(cover_id) OVER (PARTITION BY work_key) AS cover_id,
           count(*) OVER (PARTITION BY work_key) AS copies,
           (count(*) FILTER (WHERE available) OVER (PARTITION BY work_key)) AS available_copies,
           (count(*) FILTER (WHERE loanable) OVER (PARTITION BY work_key)) AS loanable_copies,
           max(trank) OVER (PARTITION BY work_key) AS schools,
           max(created_at) OVER (PARTITION BY work_key) AS newest,
           max(pop_n) OVER (PARTITION BY work_key) AS pop_n,
           max(rank) OVER (PARTITION BY work_key) AS rank
    FROM b2
    ORDER BY work_key, available DESC, inv_no
),
works AS (SELECT * FROM w0 {avail_sql})

",
        rank = filter.rank_sql,
        filter_sql = filter.sql,
    )
}

/// Get-BrowseOrder
pub fn get_browse_order(sort: &str) -> &'static str {
    match sort {
        "relevance" => "ORDER BY w.rank DESC, lower(w.title), w.inv_no",
        "new" => "ORDER BY w.newest DESC, lower(w.title), w.inv_no",
        "popular" => "ORDER BY w.pop_n DESC, w.available_copies DESC, lower(w.title), w.inv_no",
        "year" => "ORDER BY w.pub_year DESC NULLS LAST, lower(w.title), w.inv_no",
        "random" => "ORDER BY md5(w.work_key || @seed), w.inv_no",
        _ => "ORDER BY lower(w.title), w.inv_no",
    }
}

/// Invoke-BrowseWorks: Werke abfragen; liefert die Zeilen (mit `total`). `where_sql` wirkt auf `works w` (z. B. `WHERE w.pop_n > 0`).
#[allow(clippy::too_many_arguments)]
pub async fn invoke_browse_works(req: &mut Req, filter: &BrowseFilter, sort: &str, limit: i64, offset: i64, where_sql: &str, extra: &Params) -> ApiResult<Vec<Row>> {
    let popular = sort == "popular";
    let sql = format!(
        "{}SELECT {BROWSE_COLS}, count(*) OVER() AS total\nFROM works w JOIN tenants t ON t.id = w.tenant_id\n{where_sql}\n{}\nLIMIT @limit OFFSET @offset",
        get_browse_works_sql(filter, popular),
        get_browse_order(sort)
    );
    let p = merge_params(&[&filter.params, extra, &params! { "limit" => limit, "offset" => offset }]);
    req.db.rows(&sql, &p).await
}

/// Get-BrowseSeed: Startwert für die Zufallsreihenfolge (sonst das heutige Datum)
pub fn get_browse_seed(req: &Req) -> String {
    let seed = req.qs("seed");
    if imatch(&seed, r"^[A-Za-z0-9]{1,16}$") {
        return seed;
    }
    today_seed()
}

fn today_seed() -> String {
    chrono::Local::now().format("%Y%m%d").to_string()
}

fn strip_total(rows: Vec<Row>) -> Vec<Value> {
    rows.into_iter()
        .map(|mut r| {
            r.shift_remove("total");
            Value::Object(r)
        })
        .collect()
}

fn rows_value(rows: Vec<Row>) -> Value {
    Value::Array(rows.into_iter().map(Value::Object).collect())
}

// ---------------------------------------------------------------------------
// GET /api/browse – Startseite
// ---------------------------------------------------------------------------

pub async fn invoke_api_browse(req: &mut Req) -> ApiResult<Reply> {
    let f = get_browse_filter(req)?;
    let seed = get_browse_seed(req);
    let seed_p = params! { "seed" => seed.clone() };
    let mut shelves: Vec<Value> = Vec::new();
    let defs = [("new", "Neu eingetroffen", "new", ""), ("popular", "Gerade beliebt", "popular", "WHERE w.pop_n > 0"), ("random", "Zufallsfund", "random", "")];
    for (id, title, sort, where_sql) in defs {
        let rows = invoke_browse_works(req, &f, sort, 14, 0, where_sql, &seed_p).await?;
        if !rows.is_empty() {
            shelves.push(json!({ "id": id, "title": title, "sort": sort, "items": strip_total(rows) }));
        }
    }

    // Themen: die häufigsten Schlagwörter (Anzahl Werke); die ersten drei mit genug Titeln werden zusätzlich als Regal gezeigt
    let themes = get_browse_subject_facet(req, &f, 24).await?;
    let mut shown = 0;
    for th in &themes {
        if shown >= 3 {
            break;
        }
        if ps_long0(&th.v("n")) < 4 {
            continue;
        }
        let tf = BrowseFilter {
            sql: format!("{}  AND @shelfSubject = ANY(i.subject_keys)\n", f.sql),
            rank_sql: f.rank_sql.clone(),
            params: merge_params(&[&f.params, &params! { "shelfSubject" => th.s("key") }]),
            avail: f.avail,
            has_query: false,
            scope_all: f.scope_all,
        };
        let rows = invoke_browse_works(req, &tf, "random", 14, 0, "", &seed_p).await?;
        if !rows.is_empty() {
            let label = th.s("label");
            shelves.push(json!({ "id": "subject", "title": label, "subject": label, "sort": "random", "items": strip_total(rows) }));
            shown += 1;
        }
    }
    let facets = get_browse_facets(req, &f, false).await?;
    Ok(json!({
        "shelves": shelves,
        "themes": rows_value(themes),
        "categories": facets.get("categories").cloned().unwrap_or(Value::Null),
        "types": facets.get("types").cloned().unwrap_or(Value::Null),
        "total": facets.get("total").cloned().unwrap_or(Value::Null)
    })
    .into())
}

// ---------------------------------------------------------------------------
// GET /api/browse/search – Ergebnisse mit Filtern und Facetten
// ---------------------------------------------------------------------------

pub async fn invoke_api_browse_search(req: &mut Req) -> ApiResult<Reply> {
    let f = get_browse_filter(req)?;
    let mut sort = get_query_choice(req.q("sort").as_deref(), BROWSE_SORTS);
    if sort.is_empty() {
        sort = if f.has_query { "relevance".into() } else { "title".into() };
    }
    if sort == "relevance" && !f.has_query {
        sort = "title".into();
    }
    let paging = get_paging(req.q("page").as_deref(), req.q("pageSize").as_deref(), 30);
    let where_sql = if sort == "popular" && ps_eq(&req.qs("shelf"), "popular") { "WHERE w.pop_n > 0" } else { "" };
    let seed_p = params! { "seed" => get_browse_seed(req) };
    let rows = invoke_browse_works(req, &f, &sort, paging.size, paging.offset, where_sql, &seed_p).await?;
    let mut res = new_page_result(rows, &paging);
    let facets = get_browse_facets(req, &f, true).await?;
    if let Value::Object(o) = &mut res {
        o.insert("sort".into(), Value::String(sort));
        o.insert("facets".into(), Value::Object(facets));
    }
    Ok(res.into())
}

/// Get-BrowseSubjectFacet: häufigste Themen der gefundenen Werke (Schlüssel in Kleinbuchstaben, Anzeige in Originalschreibweise)
pub async fn get_browse_subject_facet(req: &mut Req, filter: &BrowseFilter, limit: i64) -> ApiResult<Vec<Row>> {
    let sql = get_browse_works_sql(filter, false)
        + "SELECT lower(s.l) AS key, min(s.l) AS label, count(*) AS n
FROM works w, unnest(bib_subject_labels(w.subjects)) AS s(l)
GROUP BY lower(s.l)
ORDER BY count(*) DESC, lower(s.l)
LIMIT @facetLimit
";
    let p = merge_params(&[&filter.params, &params! { "facetLimit" => limit }]);
    req.db.rows(&sql, &p).await
}

/// Get-BrowseFacets: Anzahl Werke je Grundart und Kategorie sowie die Gesamtzahl.
/// Mit `full` zusätzlich Sprache, Erscheinungsjahre, Themen und Schule (Schule nur bei schulübergreifender Sicht).
pub async fn get_browse_facets(req: &mut Req, filter: &BrowseFilter, full: bool) -> ApiResult<Obj> {
    let works = get_browse_works_sql(filter, false);
    let p = &filter.params;
    let mut out = Obj::new();
    let types = req.db.rows(&format!("{works}SELECT w.item_type AS key, count(*) AS n FROM works w GROUP BY w.item_type ORDER BY count(*) DESC"), p).await?;
    out.insert("types".into(), rows_value(types));
    let cats = req
        .db
        .rows(
            &format!("{works}SELECT w.category AS key, count(*) AS n FROM works w WHERE coalesce(w.category, '') <> '' GROUP BY w.category ORDER BY count(*) DESC, w.category LIMIT 30"),
            p,
        )
        .await?;
    out.insert("categories".into(), rows_value(cats));
    let tot = req.db.row(&format!("{works}SELECT count(*) AS n, min(w.pub_year) AS y0, max(w.pub_year) AS y1 FROM works w"), p).await?.unwrap_or_default();
    out.insert("total".into(), Value::from(ps_long0(&tot.v("n"))));
    if full {
        let langs = req
            .db
            .rows(
                &format!("{works}SELECT lower(w.language) AS key, min(w.language) AS label, count(*) AS n FROM works w WHERE coalesce(w.language, '') <> '' GROUP BY lower(w.language) ORDER BY count(*) DESC LIMIT 15"),
                p,
            )
            .await?;
        out.insert("languages".into(), rows_value(langs));
        out.insert("years".into(), json!({ "min": tot.v("y0"), "max": tot.v("y1") }));
        let subjects = get_browse_subject_facet(req, filter, 40).await?;
        out.insert("subjects".into(), rows_value(subjects));
        if filter.scope_all {
            let schools = req
                .db
                .rows(
                    &format!("{works}SELECT w.tenant_id AS key, t.short_name AS label, count(*) AS n FROM works w JOIN tenants t ON t.id = w.tenant_id GROUP BY w.tenant_id, t.short_name ORDER BY t.short_name"),
                    p,
                )
                .await?;
            out.insert("schools".into(), rows_value(schools));
        } else {
            out.insert("schools".into(), json!([]));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// GET /api/browse/suggest?q= – Vorschläge beim Tippen (ab 2 Zeichen)
// ---------------------------------------------------------------------------

pub async fn invoke_api_browse_suggest(req: &mut Req) -> ApiResult<Reply> {
    let mut q = req.qs("q").trim().to_string();
    if net_len(&q) < 2 {
        return Ok(json!({ "titles": [], "creators": [], "subjects": [] }).into());
    }
    if net_len(&q) > 60 {
        q = net_left(&q, 60);
    }
    let cross = cfg_b(&cfg(), "Library.CrossTenantCatalog");
    let scope = get_scope_params(req, "", cross);
    let like = like_escape(&q.to_lowercase());
    let p = merge_params(&[&scope.params(), &params! { "s" => like }]);
    let vis = format!(
        "i.status = 'active' AND i.item_type IN ('book', 'magazine', 'cd') AND (@scopeAll OR i.tenant_id = @scopeTenant){}",
        get_guest_item_sql(req, "i")
    );
    let titles = req
        .db
        .rows(
            &format!(
                "SELECT x.inv_no, x.title, x.creator, x.item_type, x.cover_id FROM (
    SELECT DISTINCT ON (i.work_key) i.inv_no, i.title, i.creator, i.item_type, i.cover_id, (lower(i.title) LIKE @s || '%') AS starts
    FROM item_full i
    WHERE {vis} AND lower(i.title) LIKE '%' || @s || '%'
    ORDER BY i.work_key, i.inv_no
) x
ORDER BY x.starts DESC, lower(x.title)
LIMIT 6"
            ),
            &p,
        )
        .await?;
    let creators = req
        .db
        .rows(
            &format!(
                "SELECT min(i.creator) AS name, count(DISTINCT i.work_key) AS n
FROM item_full i
WHERE {vis} AND lower(coalesce(i.creator, '')) LIKE '%' || @s || '%'
GROUP BY lower(i.creator)
ORDER BY count(DISTINCT i.work_key) DESC, min(i.creator)
LIMIT 4"
            ),
            &p,
        )
        .await?;
    let subjects = req
        .db
        .rows(
            &format!(
                "SELECT min(s.l) AS name, count(DISTINCT i.work_key) AS n
FROM item_full i, unnest(bib_subject_labels(i.subjects)) AS s(l)
WHERE {vis} AND lower(coalesce(i.subjects, '')) LIKE '%' || @s || '%' AND lower(s.l) LIKE '%' || @s || '%'
GROUP BY lower(s.l)
ORDER BY (lower(min(s.l)) LIKE @s || '%') DESC, count(DISTINCT i.work_key) DESC, min(s.l)
LIMIT 6"
            ),
            &p,
        )
        .await?;
    Ok(json!({ "titles": rows_value(titles), "creators": rows_value(creators), "subjects": rows_value(subjects) }).into())
}

// ---------------------------------------------------------------------------
// GET /api/browse/similar/{inv} – ähnliche Titel: gemeinsame Schlagwörter (je 2 Punkte), gleiche Reihe (3), gleiche Person (3)
// ---------------------------------------------------------------------------

pub async fn invoke_api_browse_similar(req: &mut Req) -> ApiResult<Reply> {
    let inv = format_inv_no(&req.p("inv"));
    let cross = cfg_b(&cfg(), "Library.CrossTenantCatalog");
    let scope = get_scope_params(req, "", cross);
    let guest_sql = get_guest_item_sql(req, "i");
    let src = req
        .db
        .row(
            &format!(
                "SELECT i.work_key, i.subject_keys, lower(coalesce(i.creator, '')) AS creator, lower(coalesce(i.series, '')) AS series
FROM item_full i
WHERE i.inv_no = @inv AND i.status = 'active' AND (@scopeAll OR i.tenant_id = @scopeTenant)
{guest_sql}"
            ),
            &merge_params(&[&scope.params(), &params! { "inv" => inv }]),
        )
        .await?;
    let Some(src) = src else {
        stop_api!(404, "Medium nicht gefunden.");
    };
    let keys: Vec<String> = as_list(&src.v("subjectKeys")).iter().map(ps_str).filter(|s| !s.is_empty()).collect();
    let f = BrowseFilter {
        sql: format!(
            "  AND i.work_key <> @srcWork AND ((cardinality(@srcKeys::text[]) > 0 AND i.subject_keys && @srcKeys::text[]) OR (@srcCreator <> '' AND lower(coalesce(i.creator, '')) = @srcCreator) OR (@srcSeries <> '' AND lower(coalesce(i.series, '')) = @srcSeries))\n{guest_sql}"
        ),
        rank_sql: "cardinality(ARRAY(SELECT unnest(i.subject_keys) INTERSECT SELECT unnest(@srcKeys::text[]))) * 2 + CASE WHEN @srcSeries <> '' AND lower(coalesce(i.series, '')) = @srcSeries THEN 3 ELSE 0 END + CASE WHEN @srcCreator <> '' AND lower(coalesce(i.creator, '')) = @srcCreator THEN 3 ELSE 0 END".into(),
        params: merge_params(&[
            &scope.params(),
            &params! { "srcWork" => src.s("workKey"), "srcKeys" => P::TextArr(keys), "srcCreator" => src.s("creator"), "srcSeries" => src.s("series") },
        ]),
        avail: false,
        has_query: true,
        scope_all: scope.all,
    };
    let rows = invoke_browse_works(req, &f, "relevance", 14, 0, "", &params! { "seed" => today_seed() }).await?;
    Ok(json!({ "items": strip_total(rows) }).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_are_limited_lowercased_and_escaped() {
        let t = get_browse_terms("  Harry   POTTER 50%_off a\\b ");
        assert_eq!(t, vec!["harry", "potter", "50\\%\\_off", "a\\\\b"]);
        let many = get_browse_terms("a b c d e f g h i j");
        assert_eq!(many.len(), 8);
        let long = "x".repeat(80);
        assert_eq!(get_browse_terms(&long)[0].len(), 60);
        assert!(get_browse_terms("   ").is_empty());
    }

    #[test]
    fn net_left_counts_utf16() {
        assert_eq!(net_left("äöü", 2), "äö");
        assert_eq!(net_left("a😀b", 2), "a");
        assert_eq!(net_len("a😀b"), 4);
    }

    #[test]
    fn order_by_sort() {
        assert!(get_browse_order("random").contains("@seed"));
        assert_eq!(get_browse_order("unbekannt"), "ORDER BY lower(w.title), w.inv_no");
    }

    #[test]
    fn works_sql_contains_popular_join_only_when_asked() {
        let f = BrowseFilter { sql: String::new(), rank_sql: "0".into(), params: Vec::new(), avail: true, has_query: false, scope_all: true };
        let a = get_browse_works_sql(&f, true);
        assert!(a.contains("interval '180 days'") && a.contains("WHERE w0.available_copies > 0"));
        let b = get_browse_works_sql(&BrowseFilter { avail: false, ..f }, false);
        assert!(!b.contains("180 days") && b.contains("works AS (SELECT * FROM w0 )"));
    }
}
