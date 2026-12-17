//! Fachlichkeit: Grundarten, Inventar, Benutzer, Schäden, Etiketten, Berichte, Katalogsätze, Geräte-Import.

pub mod damages;
pub mod device_import;
pub mod inventory;
pub mod kinds;
pub mod labels;
pub mod records;
pub mod reports;
pub mod users;

/// Kategorie einer Schule zum Medium (Common.ps1 `$script:SqlCatJoin`)
pub const SQL_CAT_JOIN: &str = "LEFT JOIN categories cat ON cat.tenant_id = i.tenant_id AND lower(cat.name) = lower(i.category)";

/// Leihfrist: Kategorie der Schule, dann Abweichung der Schule für die Grundart, dann die Grundart, sonst 14 Tage (`$script:SqlLoanDays`)
pub const SQL_LOAN_DAYS: &str = "coalesce(cat.loan_days, (SELECT o.loan_days FROM tenant_kind_days o WHERE o.tenant_id = i.tenant_id AND o.kind_key = i.item_type), (SELECT k.loan_days FROM item_kinds k WHERE k.key = i.item_type), 14)";
