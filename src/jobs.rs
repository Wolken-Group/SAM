//! Hintergrundarbeiten des Hauptprozesses (Start-Bibliothek.ps1, Hauptschleife; Db.ps1 `Invoke-Housekeeping`).
//!
//! Takte wie im Original: Sitzungen und abgelaufener Notfallzugang alle 60 s, Wartung alle 6 h, Mail-Lauf (neu) starten alle 30 s,
//! Sicherungs-Zeitpläne alle 30 s, nächtlicher Metadaten-Abgleich alle 60 s, AD-Prüfung (neu) starten alle 30 s, AD-Zustandswechsel alle 10 s,
//! AD-Abgleich alle Auth.Ad.SyncIntervalMinutes.

use crate::config::{cfg_i, cfg_s, test_ad_enabled};
use crate::state::cfg;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Invoke-Housekeeping: Datenschutz (Anonymisierung zurückgegebener Ausleihen) und Aufräumen
pub async fn invoke_housekeeping() -> crate::error::ApiResult<()> {
    let mut conn = crate::state::db().await?;
    let c = cfg();
    let anon = cfg_i(&c, "Library.AnonymizeReturnedLoansAfterDays");
    if anon > 0 {
        let n = conn
            .exec(
                "UPDATE loans SET borrower_sam = NULL, borrower_label = '(anonymisiert)' WHERE return_date IS NOT NULL AND return_date < now() - make_interval(days => @d) AND (borrower_sam IS NOT NULL OR borrower_label <> '(anonymisiert)')",
                &crate::params! {"d" => anon as i32},
            )
            .await?;
        if n > 0 {
            crate::log_info!("Datenschutz: {n} zurückgegebene Ausleihen anonymisiert.");
        }
    }
    let ret = cfg_i(&c, "Library.AuditRetentionDays");
    if ret > 0 {
        let n = conn.exec("DELETE FROM audit_log WHERE ts < now() - make_interval(days => @d)", &crate::params! {"d" => ret as i32}).await?;
        if n > 0 {
            crate::log_info!("Protokoll: {n} alte Einträge gelöscht.");
        }
    }
    conn.exec("DELETE FROM reservations WHERE status <> 'open' AND closed_at < now() - interval '90 days'", &crate::params! {}).await?;
    let keep = cfg_i(&c, "Library.Booking.KeepDays");
    if keep > 0 {
        let n = conn
            .exec("DELETE FROM bookings WHERE (ends_at < now() - make_interval(days => @d)) OR (status = 'cancelled' AND cancelled_at < now() - interval '30 days')", &crate::params! {"d" => keep as i32})
            .await?;
        if n > 0 {
            crate::log_info!("Kalender: {n} alte Buchungen gelöscht.");
        }
    }
    let n = crate::mail::clear_mail_outbox(&mut conn).await?;
    if n > 0 {
        crate::log_info!("Mail: {n} alte Einträge der Warteschlange gelöscht.");
    }
    let n = crate::meta::cache::clear_meta_cache(&mut conn).await?;
    if n > 0 {
        crate::log_info!("Zwischenspeicher: {n} alte Katalogdaten entfernt.");
    }
    let n = conn
        .exec(
            "DELETE FROM images m WHERE m.created_at < now() - interval '1 day'\n  AND NOT EXISTS (SELECT 1 FROM meta_records r WHERE r.cover_id = m.id)\n  AND NOT EXISTS (SELECT 1 FROM meta_changes c WHERE c.status = 'pending' AND c.changes->'coverId'->>'new' = m.id::text)\n",
            &crate::params! {},
        )
        .await?;
    if n > 0 {
        crate::log_info!("Bilder: {n} nicht mehr verwendete Bilder gelöscht.");
    }
    Ok(())
}

async fn stop_expired_rescue_tick() {
    match crate::state::db().await {
        Ok(mut rc) => {
            if let Err(e) = crate::auth::rescue::stop_expired_rescue(&mut rc).await {
                crate::log_error!("Notfallzugang (Ablauf): {e}");
            }
        }
        Err(e) => crate::log_error!("Notfallzugang (Ablauf): {e}"),
    }
}

fn since(t: Option<Instant>, now: Instant) -> Duration {
    match t {
        Some(t) => now.duration_since(t),
        None => Duration::MAX,
    }
}

/// Hauptschleife: läuft, bis `running` false wird
pub async fn main_loop(running: Arc<AtomicBool>) {
    let mut last_cleanup = Some(Instant::now());
    let mut last_house: Option<Instant> = None;
    let mut last_mail_start: Option<Instant> = None;
    let mut last_backup_tick: Option<Instant> = None;
    let mut last_meta_sync_tick: Option<Instant> = None;
    let mut last_ad_health_start: Option<Instant> = None;
    let mut last_ad_health_tick: Option<Instant> = None;
    let mut last_sync: Option<Instant> = None;
    let mut last_update_tick = Some(Instant::now());
    let mut mail_handle: Option<tokio::task::JoinHandle<()>> = None;

    crate::backup::reset_backup_stale_runs_logged().await;

    while running.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if !running.load(Ordering::SeqCst) {
            break;
        }
        let now = Instant::now();
        let c = cfg();

        if since(last_cleanup, now) >= Duration::from_secs(60) {
            crate::auth::session::remove_expired_sessions();
            stop_expired_rescue_tick().await;
            last_cleanup = Some(now);
        }
        if since(last_house, now) >= Duration::from_secs(6 * 3600) {
            tokio::spawn(async {
                if let Err(e) = invoke_housekeeping().await {
                    crate::log_error!("Wartung fehlgeschlagen: {e}");
                }
            });
            last_house = Some(now);
        }
        // Mail-Hintergrundlauf starten bzw. neu starten, falls er ausgefallen ist (höchstens alle 30 Sekunden)
        if cfg_s(&c, "Mail.Mode") != "Off" && since(last_mail_start, now) >= Duration::from_secs(30) {
            let finished = match &mail_handle {
                None => true,
                Some(h) => h.is_finished(),
            };
            if finished {
                if let Some(h) = mail_handle.take() {
                    if let Err(e) = h.await {
                        crate::log_error!("Mail-Lauf beendet: {e}");
                    }
                }
                mail_handle = Some(crate::mail::start_mail_loop(running.clone()));
                last_mail_start = Some(now);
            }
        }
        // automatische Sicherung: Zeitplan prüfen (alle 30 Sekunden; der Lauf selbst läuft als eigene Aufgabe)
        if since(last_backup_tick, now) >= Duration::from_secs(30) {
            last_backup_tick = Some(now);
            crate::backup::scheduler_ticks().await;
        }
        // Metadaten-Manager: nächtlicher Abgleich der Katalogdaten
        if since(last_meta_sync_tick, now) >= Duration::from_secs(60) {
            last_meta_sync_tick = Some(now);
            crate::meta::sync_tick().await;
        }
        // Updates: Suche nach neuen Versionen und automatische Installation (läuft im Hintergrund)
        if since(last_update_tick, now) >= Duration::from_secs(60) {
            last_update_tick = Some(now);
            crate::update::scheduler_tick();
        }
        // AD-Zustand: Hintergrundprüfung am Laufen halten und Zustandswechsel ins Protokoll schreiben
        if since(last_ad_health_start, now) >= Duration::from_secs(30) && !crate::ad::health::LOOP_ALIVE.load(Ordering::SeqCst) {
            crate::ad::health::start_ad_health_loop(running.clone());
            last_ad_health_start = Some(now);
        }
        if since(last_ad_health_tick, now) >= Duration::from_secs(10) {
            last_ad_health_tick = Some(now);
            crate::ad::health::update_ad_health_transition().await;
        }
        // AD-Abgleich (nur mit eingerichtetem AD)
        let iv = cfg_i(&c, "Auth.Ad.SyncIntervalMinutes").max(0) as u64;
        if since(last_sync, now) >= Duration::from_secs(iv * 60) {
            if test_ad_enabled(&c) {
                crate::ad::sync::start_ad_sync_async();
            }
            last_sync = Some(now);
        }
    }
}
