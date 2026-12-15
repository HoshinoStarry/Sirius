use crate::db::{
    mysql_schema_ddl, AccountRow, AnnouncementRecord, AssetZipEntryRecord,
    AuditionClearPartyRecord, CdkeyRecord, CdkeyRedemptionRecord, CircleActivityLogRecord,
    CircleChatRecord, CircleInviteRecord, CircleReadStateRecord, CircleRequestRecord,
    CustomChartDetailRecord, CustomChartRecord, CustomEventProgressRecord, CustomEventRecord,
    DeveloperApiKeyRecord, DeveloperApplicationRecord, GachaHistoryRecord, GachaUserStateRecord,
    LeagueScoreRecord, LeagueSeasonRecord, LoginBonusRecord, MasterdataPatchRecord,
    MultiRoomMemberRecord, MultiRoomRecord, UserAlbumRecord, UserCustomChartPushRecord,
    UserLoginBonusProgressRow, UserPhotoRecord, WebPasskeyRow, WebShopClaimRecord,
    WebShopOfferRecord, WebUserGameBindingRow, WebUserRow,
};
use anyhow::Result;
use mysql::prelude::*;
use mysql::{params, Opts, Params, Pool, Row, TxOpts, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub fn connect_and_init(url: &str) -> Result<Pool> {
    let opts = Opts::from_url(url)
        .map_err(|e| anyhow::anyhow!("Invalid MySQL URL ({url}): {e}"))?;
    let pool = Pool::new(opts)
        .map_err(|e| anyhow::anyhow!("Failed to create MySQL connection pool: {e}"))?;
    init_schema_mysql(&pool)?;
    Ok(pool)
}

pub fn init_schema_mysql(pool: &Pool) -> Result<()> {
    let mut conn = pool.get_conn()?;
    for ddl in mysql_schema_ddl() {
        conn.query_drop(*ddl)?;
    }

    // Idempotent incremental columns on custom_charts (mirrors SQLite PRAGMA table_info check)
    let existing_cols: HashSet<String> = conn
        .query_map(
            "SELECT COLUMN_NAME FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'custom_charts'",
            |col_name: String| col_name,
        )?
        .into_iter()
        .collect();
    if !existing_cols.is_empty() {
        if !existing_cols.contains("author_web_user_id") {
            conn.query_drop(
                "ALTER TABLE custom_charts ADD COLUMN author_web_user_id BIGINT NULL",
            )?;
        }
        if !existing_cols.contains("author_name") {
            conn.query_drop(
                "ALTER TABLE custom_charts ADD COLUMN author_name VARCHAR(255) NOT NULL DEFAULT ''",
            )?;
        }
        if !existing_cols.contains("approval_status") {
            conn.query_drop(
                "ALTER TABLE custom_charts ADD COLUMN approval_status VARCHAR(64) NOT NULL DEFAULT 'approved'",
            )?;
        }
        if !existing_cols.contains("audio_source_path") {
            conn.query_drop(
                "ALTER TABLE custom_charts ADD COLUMN audio_source_path VARCHAR(512) NOT NULL DEFAULT ''",
            )?;
        }
        if !existing_cols.contains("audio_acb_path") {
            conn.query_drop(
                "ALTER TABLE custom_charts ADD COLUMN audio_acb_path VARCHAR(512) NOT NULL DEFAULT ''",
            )?;
        }
        if !existing_cols.contains("audio_awb_path") {
            conn.query_drop(
                "ALTER TABLE custom_charts ADD COLUMN audio_awb_path VARCHAR(512) NOT NULL DEFAULT ''",
            )?;
        }
        if !existing_cols.contains("audio_status") {
            conn.query_drop(
                "ALTER TABLE custom_charts ADD COLUMN audio_status VARCHAR(32) NOT NULL DEFAULT 'none'",
            )?;
        }
        if !existing_cols.contains("audio_error") {
            conn.query_drop("ALTER TABLE custom_charts ADD COLUMN audio_error LONGTEXT NULL")?;
            conn.query_drop("UPDATE custom_charts SET audio_error = '' WHERE audio_error IS NULL")?;
            conn.query_drop("ALTER TABLE custom_charts MODIFY COLUMN audio_error LONGTEXT NOT NULL")?;
        }
    }

    // Idempotent incremental role column on web_users
    let web_user_cols: HashSet<String> = conn
        .query_map(
            "SELECT COLUMN_NAME FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'web_users'",
            |col_name: String| col_name,
        )?
        .into_iter()
        .collect();
    if !web_user_cols.is_empty() && !web_user_cols.contains("role") {
        conn.query_drop(
            "ALTER TABLE web_users ADD COLUMN role VARCHAR(32) NOT NULL DEFAULT 'player'",
        )?;
    }
    if !web_user_cols.is_empty() && !web_user_cols.contains("email") {
        conn.query_drop(
            "ALTER TABLE web_users ADD COLUMN email VARCHAR(255) NOT NULL DEFAULT ''",
        )?;
    }
    if !web_user_cols.is_empty() && !web_user_cols.contains("canonical_email") {
        conn.query_drop(
            "ALTER TABLE web_users ADD COLUMN canonical_email VARCHAR(255) NOT NULL DEFAULT ''",
        )?;
        let _ = conn.query_drop(
            "ALTER TABLE web_users ADD INDEX idx_web_users_canonical_email (canonical_email)",
        );
    }
    if !web_user_cols.is_empty() && !web_user_cols.contains("email_verified_at") {
        conn.query_drop(
            "ALTER TABLE web_users ADD COLUMN email_verified_at BIGINT NOT NULL DEFAULT 0",
        )?;
    }

    // Idempotent incremental warned_until column on accounts
    let account_cols: HashSet<String> = conn
        .query_map(
            "SELECT COLUMN_NAME FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'accounts'",
            |col_name: String| col_name,
        )?
        .into_iter()
        .collect();
    if !account_cols.is_empty() && !account_cols.contains("warned_until") {
        conn.query_drop("ALTER TABLE accounts ADD COLUMN warned_until BIGINT NULL")?;
    }
    Ok(())
}

fn col<T: FromValue>(row: &mut Row, idx: usize) -> Result<T> {
    row.take_opt::<T, usize>(idx)
        .ok_or_else(|| anyhow::anyhow!("missing column {idx}"))?
        .map_err(|e| anyhow::anyhow!("column {idx} decode error: {e}"))
}

fn opt_i64_to_bool(v: i64) -> bool {
    v != 0
}

fn bool_to_i64(b: bool) -> i64 {
    if b {
        1
    } else {
        0
    }
}

fn map_account_row(mut r: Row) -> Result<AccountRow> {
    Ok(AccountRow {
        user_id: col(&mut r, 0)?,
        credential: col(&mut r, 1)?,
        api_token: col(&mut r, 2)?,
        platform: col(&mut r, 3)?,
        ban_level: col(&mut r, 4)?,
        registered_at: col(&mut r, 5)?,
        last_login_at: col(&mut r, 6)?,
        warned_until: col(&mut r, 7)?,
    })
}

fn map_asset_entry_row(mut r: Row) -> Result<AssetZipEntryRecord> {
    Ok(AssetZipEntryRecord {
        id: col(&mut r, 0)?,
        source_id: col(&mut r, 1)?,
        source_kind: col(&mut r, 2)?,
        category: col(&mut r, 3)?,
        platform: col(&mut r, 4)?,
        rel_path: col(&mut r, 5)?,
        zip_location: col(&mut r, 6)?,
        zip_name: col(&mut r, 7)?,
        lh_offset: col::<i64>(&mut r, 8)? as u64,
        comp_size: col::<i64>(&mut r, 9)? as u64,
        uncomp_size: col::<i64>(&mut r, 10)? as u64,
        method: col::<i64>(&mut r, 11)? as u16,
        crc32: col::<i64>(&mut r, 12)? as u32,
    })
}

fn map_custom_chart_row(mut r: Row) -> Result<CustomChartRecord> {
    Ok(CustomChartRecord {
        id: col(&mut r, 0)?,
        music_id: col(&mut r, 1)?,
        difficulty: col(&mut r, 2)?,
        filename: col(&mut r, 3)?,
        title: col(&mut r, 4)?,
        composer: col(&mut r, 5)?,
        lyric_writer: col(&mut r, 6)?,
        arranger: col(&mut r, 7)?,
        level: col(&mut r, 8)?,
        note_count: col(&mut r, 9)?,
        enabled: opt_i64_to_bool(col(&mut r, 10)?),
        file_path: col(&mut r, 11)?,
        music_override_json: col(&mut r, 12)?,
        live_override_json: col(&mut r, 13)?,
        created_at: col(&mut r, 14)?,
        updated_at: col(&mut r, 15)?,
    })
}

fn map_custom_chart_detail_row(mut r: Row) -> Result<CustomChartDetailRecord> {
    Ok(CustomChartDetailRecord {
        id: col(&mut r, 0)?,
        music_id: col(&mut r, 1)?,
        difficulty: col(&mut r, 2)?,
        filename: col(&mut r, 3)?,
        title: col(&mut r, 4)?,
        composer: col(&mut r, 5)?,
        lyric_writer: col(&mut r, 6)?,
        arranger: col(&mut r, 7)?,
        level: col(&mut r, 8)?,
        note_count: col(&mut r, 9)?,
        enabled: opt_i64_to_bool(col(&mut r, 10)?),
        file_path: col(&mut r, 11)?,
        music_override_json: col(&mut r, 12)?,
        live_override_json: col(&mut r, 13)?,
        author_web_user_id: col(&mut r, 14)?,
        author_name: col(&mut r, 15)?,
        approval_status: col(&mut r, 16)?,
        audio_source_path: col(&mut r, 17)?,
        audio_acb_path: col(&mut r, 18)?,
        audio_awb_path: col(&mut r, 19)?,
        audio_status: col(&mut r, 20)?,
        audio_error: col(&mut r, 21)?,
        created_at: col(&mut r, 22)?,
        updated_at: col(&mut r, 23)?,
    })
}

fn map_custom_event_row(mut r: Row) -> Result<CustomEventRecord> {
    Ok(CustomEventRecord {
        event_id: col(&mut r, 0)?,
        name: col(&mut r, 1)?,
        description: col(&mut r, 2)?,
        event_type: col(&mut r, 3)?,
        start_date: col(&mut r, 4)?,
        end_date: col(&mut r, 5)?,
        enabled: opt_i64_to_bool(col(&mut r, 6)?),
        bonus_attribute: col(&mut r, 7)?,
        point_multiplier: col(&mut r, 8)?,
        featured_music_ids_json: col(&mut r, 9)?,
        point_rewards_json: col(&mut r, 10)?,
        ranking_rewards_json: col(&mut r, 11)?,
        master_override_json: col(&mut r, 12)?,
        created_at: col(&mut r, 13)?,
        updated_at: col(&mut r, 14)?,
    })
}

fn map_web_user_row(mut r: Row) -> Result<WebUserRow> {
    let raw_role: Option<String> = col(&mut r, 8)?;
    let role = raw_role
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "player".to_string());
    Ok(WebUserRow {
        web_user_id: col(&mut r, 0)?,
        username: col(&mut r, 1)?,
        display_name: col(&mut r, 2)?,
        password_hash: col(&mut r, 3)?,
        disabled: opt_i64_to_bool(col(&mut r, 4)?),
        active_game_user_id: col(&mut r, 5)?,
        role,
        created_at: col(&mut r, 6)?,
        updated_at: col(&mut r, 7)?,
        email: col::<Option<String>>(&mut r, 9)?.unwrap_or_default(),
        canonical_email: col::<Option<String>>(&mut r, 10)?.unwrap_or_default(),
        email_verified_at: col::<Option<i64>>(&mut r, 11)?.unwrap_or(0),
    })
}

fn map_announcement_row(mut r: Row) -> Result<AnnouncementRecord> {
    Ok(AnnouncementRecord {
        id: col(&mut r, 0)?,
        title: col(&mut r, 1)?,
        body: col(&mut r, 2)?,
        banner_path: col(&mut r, 3)?,
        notification_tab_category: col(&mut r, 4)?,
        notification_category: col(&mut r, 5)?,
        is_confirmation: opt_i64_to_bool(col(&mut r, 6)?),
        sort_order: col(&mut r, 7)?,
        enabled: opt_i64_to_bool(col(&mut r, 8)?),
        posting_at: col(&mut r, 9)?,
        last_updated_at: col(&mut r, 10)?,
        start_at: col(&mut r, 11)?,
        end_at: col(&mut r, 12)?,
        created_at: col(&mut r, 13)?,
        updated_at: col(&mut r, 14)?,
    })
}

fn map_login_bonus_row(mut r: Row) -> Result<LoginBonusRecord> {
    Ok(LoginBonusRecord {
        login_bonus_id: col(&mut r, 0)?,
        title: col(&mut r, 1)?,
        bonus_type: col(&mut r, 2)?,
        layout_type: col(&mut r, 3)?,
        start_date: col(&mut r, 4)?,
        end_date: col(&mut r, 5)?,
        message_template: col(&mut r, 6)?,
        background_image_path: col(&mut r, 7)?,
        cardboard_image_path: col(&mut r, 8)?,
        logo_image_path: col(&mut r, 9)?,
        total_days: col(&mut r, 10)?,
        is_loop: opt_i64_to_bool(col(&mut r, 11)?),
        sort_order: col(&mut r, 12)?,
        details_json: col(&mut r, 13)?,
        navigation_spine_id: col(&mut r, 14)?,
        voice_asset_id: col(&mut r, 15)?,
        send_to_inbox: opt_i64_to_bool(col(&mut r, 16)?),
        enabled: opt_i64_to_bool(col(&mut r, 17)?),
        created_at: col(&mut r, 18)?,
        updated_at: col(&mut r, 19)?,
    })
}

fn map_cdkey_row(mut r: Row) -> Result<CdkeyRecord> {
    Ok(CdkeyRecord {
        code: col(&mut r, 0)?,
        title: col(&mut r, 1)?,
        description: col(&mut r, 2)?,
        rewards_json: col(&mut r, 3)?,
        max_uses: col(&mut r, 4)?,
        used_count: col(&mut r, 5)?,
        per_user_limit: col(&mut r, 6)?,
        expires_at: col(&mut r, 7)?,
        enabled: opt_i64_to_bool(col(&mut r, 8)?),
        created_at: col(&mut r, 9)?,
        updated_at: col(&mut r, 10)?,
    })
}

fn map_web_shop_offer_row(mut r: Row) -> Result<WebShopOfferRecord> {
    Ok(WebShopOfferRecord {
        offer_id: col(&mut r, 0)?,
        title: col(&mut r, 1)?,
        description: col(&mut r, 2)?,
        category: col(&mut r, 3)?,
        price_label: col(&mut r, 4)?,
        jewel_shop_item_master_id: col(&mut r, 5)?,
        rewards_json: col(&mut r, 6)?,
        max_claims_per_user: col(&mut r, 7)?,
        enabled: opt_i64_to_bool(col(&mut r, 8)?),
        sort_order: col(&mut r, 9)?,
        created_at: col(&mut r, 10)?,
        updated_at: col(&mut r, 11)?,
    })
}

// ---- KV ----

pub fn get_kv(pool: &Pool, k: &str) -> Result<Option<String>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.exec_first("SELECT v FROM kv_state WHERE k = :k", params! { "k" => k })?)
}

pub fn set_kv(pool: &Pool, k: &str, v: &str) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO kv_state (k, v) VALUES (:k, :v)
         ON DUPLICATE KEY UPDATE v = VALUES(v)",
        params! { "k" => k, "v" => v },
    )?;
    Ok(())
}

// ---- Accounts ----

pub fn create_account(
    pool: &Pool,
    credential: &str,
    platform: &str,
    registered_at: i64,
) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    let count: i64 = tx
        .query_first("SELECT COUNT(*) FROM accounts FOR UPDATE")?
        .unwrap_or(0);
    let uid = if count == 0 {
        tx.exec_drop(
            "INSERT INTO accounts (user_id, credential, platform, registered_at, last_login_at)
             VALUES (100001, :credential, :platform, :registered_at, 0)",
            params! {
                "credential" => credential,
                "platform" => platform,
                "registered_at" => registered_at,
            },
        )?;
        100001
    } else {
        tx.exec_drop(
            "INSERT INTO accounts (credential, platform, registered_at, last_login_at)
             VALUES (:credential, :platform, :registered_at, 0)",
            params! {
                "credential" => credential,
                "platform" => platform,
                "registered_at" => registered_at,
            },
        )?;
        tx.last_insert_id()
            .ok_or_else(|| anyhow::anyhow!("missing last_insert_id after account insert"))?
            as i64
    };
    tx.commit()?;
    Ok(uid)
}

pub fn add_hash_user_id(pool: &Pool, hash_id: &str, user_id: i64) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT IGNORE INTO hash_user_id (hash_user_id, user_id) VALUES (:hash_id, :user_id)",
        params! { "hash_id" => hash_id, "user_id" => user_id },
    )?;
    Ok(())
}

pub fn get_user_id_by_hash(pool: &Pool, hash_id: &str) -> Result<Option<i64>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.exec_first(
        "SELECT user_id FROM hash_user_id WHERE hash_user_id = :hash_id",
        params! { "hash_id" => hash_id },
    )?)
}

pub fn update_account_token(pool: &Pool, user_id: i64, token: &str) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE accounts SET api_token = :token WHERE user_id = :user_id",
        params! { "token" => token, "user_id" => user_id },
    )?;
    Ok(())
}

pub fn update_last_login(pool: &Pool, user_id: i64, ts: i64) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE accounts SET last_login_at = :ts WHERE user_id = :user_id",
        params! { "ts" => ts, "user_id" => user_id },
    )?;
    Ok(())
}

pub fn get_account_by_id(pool: &Pool, user_id: i64) -> Result<Option<AccountRow>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT user_id, credential, api_token, platform, ban_level, registered_at, last_login_at, warned_until
         FROM accounts WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    row.map(map_account_row).transpose()
}

pub fn get_account_by_credential(pool: &Pool, cred: &str) -> Result<Option<AccountRow>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT user_id, credential, api_token, platform, ban_level, registered_at, last_login_at, warned_until
         FROM accounts WHERE credential = :cred",
        params! { "cred" => cred },
    )?;
    row.map(map_account_row).transpose()
}

pub fn list_account_ids(pool: &Pool) -> Result<Vec<i64>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.query("SELECT user_id FROM accounts ORDER BY user_id ASC")?)
}

pub fn list_accounts(pool: &Pool) -> Result<Vec<AccountRow>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.query(
        "SELECT user_id, credential, api_token, platform, ban_level, registered_at, last_login_at, warned_until
         FROM accounts ORDER BY user_id ASC",
    )?;
    rows.into_iter().map(map_account_row).collect()
}

pub fn create_account_with_meta(
    pool: &Pool,
    credential: &str,
    platform: &str,
    ban_level: i64,
    registered_at: i64,
    last_login_at: i64,
) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    let count: i64 = tx
        .query_first("SELECT COUNT(*) FROM accounts FOR UPDATE")?
        .unwrap_or(0);
    let uid = if count == 0 {
        tx.exec_drop(
            "INSERT INTO accounts (user_id, credential, platform, ban_level, registered_at, last_login_at)
             VALUES (100001, :credential, :platform, :ban_level, :registered_at, :last_login_at)",
            params! {
                "credential" => credential,
                "platform" => platform,
                "ban_level" => ban_level,
                "registered_at" => registered_at,
                "last_login_at" => last_login_at,
            },
        )?;
        100001
    } else {
        tx.exec_drop(
            "INSERT INTO accounts (credential, platform, ban_level, registered_at, last_login_at)
             VALUES (:credential, :platform, :ban_level, :registered_at, :last_login_at)",
            params! {
                "credential" => credential,
                "platform" => platform,
                "ban_level" => ban_level,
                "registered_at" => registered_at,
                "last_login_at" => last_login_at,
            },
        )?;
        tx.last_insert_id()
            .ok_or_else(|| anyhow::anyhow!("missing last_insert_id after account insert"))?
            as i64
    };
    tx.commit()?;
    Ok(uid)
}

pub fn get_hash_id_for_user(pool: &Pool, user_id: i64) -> Result<Option<String>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.exec_first(
        "SELECT hash_user_id FROM hash_user_id WHERE user_id = :user_id LIMIT 1",
        params! { "user_id" => user_id },
    )?)
}

pub fn set_account_ban(
    pool: &Pool,
    user_id: i64,
    ban_level: i64,
    warned_until: Option<i64>,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE accounts SET ban_level = :ban_level, warned_until = :warned_until WHERE user_id = :user_id",
        params! { "ban_level" => ban_level, "warned_until" => warned_until, "user_id" => user_id },
    )?;
    Ok(())
}

pub fn list_user_object_counts(pool: &Pool, user_id: i64) -> Result<Vec<(String, i64)>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.exec(
        "SELECT type_name, COUNT(*) FROM user_objects
         WHERE user_id = :user_id GROUP BY type_name ORDER BY type_name ASC",
        params! { "user_id" => user_id },
    )?)
}

pub fn get_all_user_objects_grouped(
    pool: &Pool,
    user_id: i64,
) -> Result<BTreeMap<String, Vec<serde_json::Value>>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<(String, String)> = conn.exec(
        "SELECT type_name, data_json FROM user_objects
         WHERE user_id = :user_id ORDER BY type_name ASC, row_id ASC",
        params! { "user_id" => user_id },
    )?;
    let mut map: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
    for (tp, raw) in rows {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            map.entry(tp).or_default().push(val);
        }
    }
    Ok(map)
}

pub fn list_user_kv(pool: &Pool, user_id: i64) -> Result<BTreeMap<String, String>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<(String, String)> = conn.exec(
        "SELECT k, v FROM user_kv WHERE user_id = :user_id ORDER BY k ASC",
        params! { "user_id" => user_id },
    )?;
    Ok(rows.into_iter().collect())
}

pub fn list_user_friends(pool: &Pool, user_id: i64) -> Result<Vec<serde_json::Value>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<(i64, i64, i64)> = conn.exec(
        "SELECT target_user_id, status, created_at FROM friends
         WHERE user_id = :user_id ORDER BY created_at ASC",
        params! { "user_id" => user_id },
    )?;
    Ok(rows
        .into_iter()
        .map(|(target_user_id, status, created_at)| {
            serde_json::json!({
                "target_user_id": target_user_id,
                "status": status,
                "created_at": created_at,
            })
        })
        .collect())
}

pub fn list_user_circles(pool: &Pool, user_id: i64) -> Result<Vec<serde_json::Value>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<(String, i64, String)> = conn.exec(
        "SELECT cm.circle_id, cm.role, COALESCE(c.data_json, '{}')
         FROM circle_members cm
         LEFT JOIN circles c ON c.circle_id = cm.circle_id
         WHERE cm.user_id = :user_id ORDER BY cm.circle_id ASC",
        params! { "user_id" => user_id },
    )?;
    Ok(rows
        .into_iter()
        .map(|(cid, role, raw)| {
            let data: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({}));
            serde_json::json!({
                "circle_id": cid,
                "role": role,
                "data": data,
            })
        })
        .collect())
}

pub fn delete_user_all_objects(pool: &Pool, user_id: i64) -> Result<()> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "DELETE FROM user_objects WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    tx.exec_drop(
        "DELETE FROM user_kv WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    tx.commit()?;
    Ok(())
}

pub fn delete_account_completely(pool: &Pool, user_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "DELETE FROM accounts WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    let affected = tx.affected_rows();
    tx.exec_drop(
        "DELETE FROM hash_user_id WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    tx.exec_drop(
        "DELETE FROM user_objects WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    tx.exec_drop(
        "DELETE FROM user_kv WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    tx.exec_drop(
        "DELETE FROM friends WHERE user_id = :uid OR target_user_id = :uid",
        params! { "uid" => user_id },
    )?;
    tx.exec_drop(
        "DELETE FROM circle_members WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    tx.exec_drop(
        "DELETE FROM web_user_game_bindings WHERE game_user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    tx.exec_drop(
        "UPDATE web_users SET active_game_user_id = NULL WHERE active_game_user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    tx.commit()?;
    Ok(affected > 0)
}

pub fn replace_user_data_from_bundle(
    pool: &Pool,
    user_id: i64,
    objects: &BTreeMap<String, Vec<serde_json::Value>>,
    kv: &BTreeMap<String, String>,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "DELETE FROM user_objects WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    tx.exec_drop(
        "DELETE FROM user_kv WHERE user_id = :user_id",
        params! { "user_id" => user_id },
    )?;
    {
        let stmt = tx.prep(
            "INSERT INTO user_objects (user_id, type_name, row_id, data_json)
             VALUES (?, ?, ?, ?)
             ON DUPLICATE KEY UPDATE data_json = VALUES(data_json)",
        )?;
        for (type_name, rows) in objects {
            let is_acct = matches!(
                type_name.as_str(),
                "User"
                    | "UserProfile"
                    | "HomeDisplayPreference"
                    | "UserPreference"
                    | "UserBonus"
                    | "Currency"
                    | "Restriction"
                    | "Notification"
            );
            for (idx, row) in rows.iter().enumerate() {
                let mut normalized = row.clone();
                let row_id = if is_acct {
                    user_id
                } else {
                    normalized
                        .get("id")
                        .and_then(|v| v.as_i64())
                        .unwrap_or((idx + 1) as i64)
                };
                if let Some(m) = normalized.as_object_mut() {
                    m.insert("userId".to_string(), serde_json::json!(user_id));
                    if is_acct || !m.contains_key("id") {
                        m.insert("id".to_string(), serde_json::json!(row_id));
                    }
                }
                let json_str = serde_json::to_string(&normalized)?;
                tx.exec_drop(&stmt, (user_id, type_name.as_str(), row_id, json_str))?;
            }
        }
    }
    {
        let kv_stmt = tx.prep(
            "INSERT INTO user_kv (user_id, k, v) VALUES (?, ?, ?)
             ON DUPLICATE KEY UPDATE v = VALUES(v)",
        )?;
        for (k, v) in kv {
            tx.exec_drop(&kv_stmt, (user_id, k.as_str(), v.as_str()))?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn list_indexed_music_ids(pool: &Pool) -> Result<Vec<i64>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<String> = conn.query(
        "SELECT DISTINCT rel_path FROM asset_zip_index WHERE category = 'Notations'",
    )?;
    let mut ids = BTreeSet::new();
    for row in rows {
        let trimmed = row.trim_start_matches('/');
        if let Some((first, _)) = trimmed.split_once('/') {
            if let Ok(mid) = first.parse::<i64>() {
                if mid > 0 && mid != 9999 {
                    ids.insert(mid);
                }
            }
        }
    }
    Ok(ids.into_iter().collect())
}

// ---- Generic user_objects JSON store ----

pub fn upsert_user_object(
    pool: &Pool,
    user_id: i64,
    type_name: &str,
    row_id: i64,
    data: &serde_json::Value,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    let json_str = serde_json::to_string(data)?;
    conn.exec_drop(
        "INSERT INTO user_objects (user_id, type_name, row_id, data_json)
         VALUES (:user_id, :type_name, :row_id, :data_json)
         ON DUPLICATE KEY UPDATE data_json = VALUES(data_json)",
        params! {
            "user_id" => user_id,
            "type_name" => type_name,
            "row_id" => row_id,
            "data_json" => json_str,
        },
    )?;
    Ok(())
}

pub fn upsert_user_objects_batch(
    pool: &Pool,
    user_id: i64,
    items: &[(String, i64, serde_json::Value)],
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    {
        let stmt = tx.prep(
            "INSERT INTO user_objects (user_id, type_name, row_id, data_json)
             VALUES (?, ?, ?, ?)
             ON DUPLICATE KEY UPDATE data_json = VALUES(data_json)",
        )?;
        for (type_name, row_id, data) in items {
            let json_str = serde_json::to_string(data)?;
            tx.exec_drop(&stmt, (user_id, type_name.as_str(), *row_id, json_str))?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn get_user_objects(
    pool: &Pool,
    user_id: i64,
    type_name: &str,
) -> Result<Vec<serde_json::Value>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<String> = conn.exec(
        "SELECT data_json FROM user_objects
         WHERE user_id = :user_id AND type_name = :type_name
         ORDER BY row_id ASC",
        params! { "user_id" => user_id, "type_name" => type_name },
    )?;
    let mut out = Vec::new();
    for s in rows {
        if let Ok(v) = serde_json::from_str(&s) {
            out.push(v);
        }
    }
    Ok(out)
}

pub fn get_user_object(
    pool: &Pool,
    user_id: i64,
    type_name: &str,
    row_id: i64,
) -> Result<Option<serde_json::Value>> {
    let mut conn = pool.get_conn()?;
    let s: Option<String> = conn.exec_first(
        "SELECT data_json FROM user_objects
         WHERE user_id = :user_id AND type_name = :type_name AND row_id = :row_id",
        params! { "user_id" => user_id, "type_name" => type_name, "row_id" => row_id },
    )?;
    match s {
        Some(txt) => Ok(Some(serde_json::from_str(&txt)?)),
        None => Ok(None),
    }
}

pub fn delete_user_object(
    pool: &Pool,
    user_id: i64,
    type_name: &str,
    row_id: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM user_objects WHERE user_id = :user_id AND type_name = :type_name AND row_id = :row_id",
        params! { "user_id" => user_id, "type_name" => type_name, "row_id" => row_id },
    )?;
    Ok(())
}

pub fn next_user_object_id(pool: &Pool, user_id: i64, type_name: &str) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    let max_id: Option<i64> = conn
        .exec_first::<Option<i64>, _, _>(
            "SELECT MAX(row_id) FROM user_objects WHERE user_id = :user_id AND type_name = :type_name",
            params! { "user_id" => user_id, "type_name" => type_name },
        )?
        .flatten();
    Ok(max_id.unwrap_or(0) + 1)
}

pub fn get_user_kv(pool: &Pool, user_id: i64, k: &str) -> Result<Option<String>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.exec_first(
        "SELECT v FROM user_kv WHERE user_id = :user_id AND k = :k",
        params! { "user_id" => user_id, "k" => k },
    )?)
}

pub fn set_user_kv(pool: &Pool, user_id: i64, k: &str, v: &str) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO user_kv (user_id, k, v) VALUES (:user_id, :k, :v)
         ON DUPLICATE KEY UPDATE v = VALUES(v)",
        params! { "user_id" => user_id, "k" => k, "v" => v },
    )?;
    Ok(())
}

pub fn delete_user_kv(pool: &Pool, user_id: i64, k: &str) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM user_kv WHERE user_id = :user_id AND k = :k",
        params! { "user_id" => user_id, "k" => k },
    )?;
    Ok(())
}

// ---- Asset ZIP Index ----

pub fn clear_asset_index_for_source(pool: &Pool, source_id: &str) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM asset_zip_index WHERE source_id = :source_id",
        params! { "source_id" => source_id },
    )?;
    Ok(())
}

pub fn clear_all_asset_index(pool: &Pool) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.query_drop("DELETE FROM asset_zip_index")?;
    Ok(())
}

pub fn insert_asset_entries(pool: &Pool, entries: &[AssetZipEntryRecord]) -> Result<()> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    {
        let stmt = tx.prep(
            "INSERT INTO asset_zip_index (
                source_id, source_kind, category, platform, rel_path,
                zip_location, zip_name, lh_offset, comp_size, uncomp_size, method, crc32
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?;
        for e in entries {
            tx.exec_drop(
                &stmt,
                (
                    e.source_id.as_str(),
                    e.source_kind.as_str(),
                    e.category.as_str(),
                    e.platform.as_str(),
                    e.rel_path.as_str(),
                    e.zip_location.as_str(),
                    e.zip_name.as_str(),
                    e.lh_offset as i64,
                    e.comp_size as i64,
                    e.uncomp_size as i64,
                    e.method as i64,
                    e.crc32 as i64,
                ),
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn find_asset_entry(
    pool: &Pool,
    category: &str,
    platform: &str,
    rel_path: &str,
) -> Result<Option<AssetZipEntryRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT id, source_id, source_kind, category, platform, rel_path,
                zip_location, zip_name, lh_offset, comp_size, uncomp_size, method, crc32
         FROM asset_zip_index
         WHERE category = :category AND platform = :platform AND rel_path = :rel_path
         ORDER BY CASE WHEN source_kind = 'local' THEN 0 ELSE 1 END, id ASC
         LIMIT 1",
        params! { "category" => category, "platform" => platform, "rel_path" => rel_path },
    )?;
    row.map(map_asset_entry_row).transpose()
}

pub fn find_first_by_category(
    pool: &Pool,
    category: &str,
    platform: &str,
) -> Result<Option<AssetZipEntryRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT id, source_id, source_kind, category, platform, rel_path,
                zip_location, zip_name, lh_offset, comp_size, uncomp_size, method, crc32
         FROM asset_zip_index
         WHERE category = :category AND platform = :platform
         ORDER BY CASE WHEN source_kind = 'local' THEN 0 ELSE 1 END, id ASC
         LIMIT 1",
        params! { "category" => category, "platform" => platform },
    )?;
    row.map(map_asset_entry_row).transpose()
}

pub fn asset_index_stats(pool: &Pool) -> Result<Vec<(String, String, i64)>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.query(
        "SELECT category, platform, COUNT(*) FROM asset_zip_index
         GROUP BY category, platform ORDER BY category, platform",
    )?)
}

// ---- LRU Cache metadata ----

pub fn touch_cache_entry(
    pool: &Pool,
    cache_key: &str,
    file_path: &str,
    size_bytes: u64,
    now: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO asset_cache_lru (cache_key, file_path, size_bytes, last_accessed)
         VALUES (:cache_key, :file_path, :size_bytes, :last_accessed)
         ON DUPLICATE KEY UPDATE
           file_path = VALUES(file_path),
           size_bytes = VALUES(size_bytes),
           last_accessed = VALUES(last_accessed)",
        params! {
            "cache_key" => cache_key,
            "file_path" => file_path,
            "size_bytes" => size_bytes as i64,
            "last_accessed" => now,
        },
    )?;
    Ok(())
}

pub fn total_cache_bytes(pool: &Pool) -> Result<u64> {
    let mut conn = pool.get_conn()?;
    let total: i64 = conn
        .query_first("SELECT CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) FROM asset_cache_lru")?
        .unwrap_or(0);
    Ok(total.max(0) as u64)
}

pub fn evict_lru_until(pool: &Pool, max_bytes: u64) -> Result<Vec<String>> {
    let mut conn = pool.get_conn()?;
    let mut total: i64 = conn
        .query_first("SELECT CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) FROM asset_cache_lru")?
        .unwrap_or(0);
    let mut removed_paths = Vec::new();
    if total.max(0) as u64 <= max_bytes {
        return Ok(removed_paths);
    }
    let entries: Vec<(String, String, i64)> = conn.query(
        "SELECT cache_key, file_path, size_bytes FROM asset_cache_lru ORDER BY last_accessed ASC",
    )?;
    for (k, p, sz) in entries {
        if total.max(0) as u64 <= max_bytes {
            break;
        }
        conn.exec_drop(
            "DELETE FROM asset_cache_lru WHERE cache_key = :k",
            params! { "k" => k },
        )?;
        removed_paths.push(p);
        total -= sz;
    }
    Ok(removed_paths)
}

pub fn clear_cache_table(pool: &Pool) -> Result<Vec<String>> {
    let mut conn = pool.get_conn()?;
    let paths: Vec<String> = conn.query("SELECT file_path FROM asset_cache_lru")?;
    conn.query_drop("DELETE FROM asset_cache_lru")?;
    Ok(paths)
}

// ---- Custom Charts ----

pub fn upsert_custom_chart(pool: &Pool, rec: &CustomChartRecord) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO custom_charts (
            music_id, difficulty, filename, title, composer, lyric_writer, arranger,
            level, note_count, enabled, file_path, music_override_json, live_override_json,
            created_at, updated_at
         ) VALUES (
            :music_id, :difficulty, :filename, :title, :composer, :lyric_writer, :arranger,
            :level, :note_count, :enabled, :file_path, :music_override_json, :live_override_json,
            :created_at, :updated_at
         )
         ON DUPLICATE KEY UPDATE
            difficulty = VALUES(difficulty),
            title = VALUES(title),
            composer = VALUES(composer),
            lyric_writer = VALUES(lyric_writer),
            arranger = VALUES(arranger),
            level = VALUES(level),
            note_count = VALUES(note_count),
            enabled = VALUES(enabled),
            file_path = VALUES(file_path),
            music_override_json = VALUES(music_override_json),
            live_override_json = VALUES(live_override_json),
            updated_at = VALUES(updated_at)",
        params! {
            "music_id" => rec.music_id,
            "difficulty" => rec.difficulty,
            "filename" => rec.filename.as_str(),
            "title" => rec.title.as_str(),
            "composer" => rec.composer.as_str(),
            "lyric_writer" => rec.lyric_writer.as_str(),
            "arranger" => rec.arranger.as_str(),
            "level" => rec.level,
            "note_count" => rec.note_count,
            "enabled" => bool_to_i64(rec.enabled),
            "file_path" => rec.file_path.as_str(),
            "music_override_json" => rec.music_override_json.as_str(),
            "live_override_json" => rec.live_override_json.as_str(),
            "created_at" => rec.created_at,
            "updated_at" => rec.updated_at,
        },
    )?;
    let id: i64 = conn
        .exec_first(
            "SELECT id FROM custom_charts WHERE music_id = :music_id AND filename = :filename",
            params! { "music_id" => rec.music_id, "filename" => rec.filename.as_str() },
        )?
        .ok_or_else(|| anyhow::anyhow!("custom_chart missing after upsert"))?;
    Ok(id)
}

pub fn list_custom_charts(pool: &Pool) -> Result<Vec<CustomChartRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.query(
        "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                level, note_count, enabled, file_path, music_override_json, live_override_json,
                created_at, updated_at
         FROM custom_charts ORDER BY updated_at DESC, id DESC",
    )?;
    rows.into_iter().map(map_custom_chart_row).collect()
}

pub fn get_custom_chart(pool: &Pool, id: i64) -> Result<Option<CustomChartRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                level, note_count, enabled, file_path, music_override_json, live_override_json,
                created_at, updated_at
         FROM custom_charts WHERE id = :id",
        params! { "id" => id },
    )?;
    row.map(map_custom_chart_row).transpose()
}

pub fn find_enabled_custom_chart(
    pool: &Pool,
    music_id: i64,
    filename: &str,
) -> Result<Option<CustomChartRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                level, note_count, enabled, file_path, music_override_json, live_override_json,
                created_at, updated_at
         FROM custom_charts
         WHERE music_id = :music_id AND filename = :filename AND enabled = 1 AND approval_status = 'approved'
         LIMIT 1",
        params! { "music_id" => music_id, "filename" => filename },
    )?;
    row.map(map_custom_chart_row).transpose()
}

pub fn list_approved_enabled_custom_charts(pool: &Pool) -> Result<Vec<CustomChartRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.query(
        "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                level, note_count, enabled, file_path, music_override_json, live_override_json,
                created_at, updated_at
         FROM custom_charts
         WHERE enabled = 1 AND approval_status = 'approved'
         ORDER BY updated_at DESC, id DESC",
    )?;
    rows.into_iter().map(map_custom_chart_row).collect()
}

pub fn list_custom_charts_with_meta(
    pool: &Pool,
    approval_status: Option<&str>,
    author_web_user_id: Option<i64>,
) -> Result<Vec<CustomChartDetailRecord>> {
    let mut conn = pool.get_conn()?;
    let mut sql = String::from(
        "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                level, note_count, enabled, file_path, music_override_json, live_override_json,
                author_web_user_id, author_name, approval_status,
                audio_source_path, audio_acb_path, audio_awb_path, audio_status, audio_error,
                created_at, updated_at
         FROM custom_charts WHERE 1=1",
    );
    let mut binds: Vec<Value> = Vec::new();
    if let Some(st) = approval_status {
        binds.push(Value::from(st.to_string()));
        sql.push_str(" AND approval_status = ?");
    }
    if let Some(wid) = author_web_user_id {
        binds.push(Value::from(wid));
        sql.push_str(" AND author_web_user_id = ?");
    }
    sql.push_str(" ORDER BY updated_at DESC, id DESC");
    let rows: Vec<Row> = conn.exec(sql, Params::Positional(binds))?;
    rows.into_iter().map(map_custom_chart_detail_row).collect()
}

pub fn get_custom_chart_with_meta(
    pool: &Pool,
    id: i64,
) -> Result<Option<CustomChartDetailRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                level, note_count, enabled, file_path, music_override_json, live_override_json,
                author_web_user_id, author_name, approval_status,
                audio_source_path, audio_acb_path, audio_awb_path, audio_status, audio_error,
                created_at, updated_at
         FROM custom_charts WHERE id = :id",
        params! { "id" => id },
    )?;
    row.map(map_custom_chart_detail_row).transpose()
}

pub fn update_custom_chart_audio(
    pool: &Pool,
    chart_id: i64,
    source_path: &str,
    acb_path: &str,
    awb_path: &str,
    status: &str,
    error: &str,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE custom_charts
         SET audio_source_path = :source_path,
             audio_acb_path = :acb_path,
             audio_awb_path = :awb_path,
             audio_status = :status,
             audio_error = :error
         WHERE id = :chart_id",
        params! {
            "source_path" => source_path,
            "acb_path" => acb_path,
            "awb_path" => awb_path,
            "status" => status,
            "error" => error,
            "chart_id" => chart_id,
        },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM custom_charts WHERE id = :chart_id",
        params! { "chart_id" => chart_id },
    )?;
    Ok(exists.is_some())
}

pub fn find_approved_chart_audio_by_music(
    pool: &Pool,
    music_id: i64,
) -> Result<Option<(String, String)>> {
    let mut conn = pool.get_conn()?;
    let row: Option<(String, String)> = conn.exec_first(
        "SELECT audio_acb_path, audio_awb_path
         FROM custom_charts
         WHERE music_id = :music_id
           AND enabled = 1
           AND approval_status = 'approved'
           AND audio_status = 'converted'
         ORDER BY id DESC
         LIMIT 1",
        params! { "music_id" => music_id },
    )?;
    Ok(row)
}

pub fn set_custom_chart_submission_meta(
    pool: &Pool,
    id: i64,
    author_web_user_id: Option<i64>,
    author_name: &str,
    approval_status: &str,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE custom_charts
         SET author_web_user_id = :author_web_user_id, author_name = :author_name, approval_status = :approval_status
         WHERE id = :id",
        params! {
            "author_web_user_id" => author_web_user_id,
            "author_name" => author_name,
            "approval_status" => approval_status,
            "id" => id,
        },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM custom_charts WHERE id = :id",
        params! { "id" => id },
    )?;
    Ok(exists.is_some())
}

pub fn set_custom_chart_approval(
    pool: &Pool,
    id: i64,
    approval_status: &str,
    enabled: bool,
    now: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE custom_charts
         SET approval_status = :approval_status, enabled = :enabled, updated_at = :now
         WHERE id = :id",
        params! {
            "approval_status" => approval_status,
            "enabled" => bool_to_i64(enabled),
            "now" => now,
            "id" => id,
        },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM custom_charts WHERE id = :id",
        params! { "id" => id },
    )?;
    Ok(exists.is_some())
}

pub fn set_custom_chart_enabled(pool: &Pool, id: i64, enabled: bool, now: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE custom_charts SET enabled = :enabled, updated_at = :now WHERE id = :id",
        params! { "enabled" => bool_to_i64(enabled), "now" => now, "id" => id },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM custom_charts WHERE id = :id",
        params! { "id" => id },
    )?;
    Ok(exists.is_some())
}

pub fn delete_custom_chart(pool: &Pool, id: i64) -> Result<Option<CustomChartRecord>> {
    let existing = get_custom_chart(pool, id)?;
    if existing.is_some() {
        let mut conn = pool.get_conn()?;
        conn.exec_drop(
            "DELETE FROM custom_charts WHERE id = :id",
            params! { "id" => id },
        )?;
    }
    Ok(existing)
}

// ---- Custom Events & Progress ----

pub fn next_custom_event_id(pool: &Pool) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    let max_id: Option<i64> = conn
        .query_first::<Option<i64>, _>("SELECT MAX(event_id) FROM custom_events")?
        .flatten();
    Ok(max_id.unwrap_or(900_000).max(900_000) + 1)
}

pub fn upsert_custom_event(pool: &Pool, ev: &CustomEventRecord) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO custom_events (
            event_id, name, description, event_type, start_date, end_date,
            enabled, bonus_attribute, point_multiplier, featured_music_ids_json,
            point_rewards_json, ranking_rewards_json, master_override_json,
            created_at, updated_at
         ) VALUES (
            :event_id, :name, :description, :event_type, :start_date, :end_date,
            :enabled, :bonus_attribute, :point_multiplier, :featured_music_ids_json,
            :point_rewards_json, :ranking_rewards_json, :master_override_json,
            :created_at, :updated_at
         )
         ON DUPLICATE KEY UPDATE
            name = VALUES(name),
            description = VALUES(description),
            event_type = VALUES(event_type),
            start_date = VALUES(start_date),
            end_date = VALUES(end_date),
            enabled = VALUES(enabled),
            bonus_attribute = VALUES(bonus_attribute),
            point_multiplier = VALUES(point_multiplier),
            featured_music_ids_json = VALUES(featured_music_ids_json),
            point_rewards_json = VALUES(point_rewards_json),
            ranking_rewards_json = VALUES(ranking_rewards_json),
            master_override_json = VALUES(master_override_json),
            updated_at = VALUES(updated_at)",
        params! {
            "event_id" => ev.event_id,
            "name" => ev.name.as_str(),
            "description" => ev.description.as_str(),
            "event_type" => ev.event_type,
            "start_date" => ev.start_date.as_str(),
            "end_date" => ev.end_date.as_str(),
            "enabled" => bool_to_i64(ev.enabled),
            "bonus_attribute" => ev.bonus_attribute,
            "point_multiplier" => ev.point_multiplier,
            "featured_music_ids_json" => ev.featured_music_ids_json.as_str(),
            "point_rewards_json" => ev.point_rewards_json.as_str(),
            "ranking_rewards_json" => ev.ranking_rewards_json.as_str(),
            "master_override_json" => ev.master_override_json.as_str(),
            "created_at" => ev.created_at,
            "updated_at" => ev.updated_at,
        },
    )?;
    Ok(())
}

pub fn list_custom_events(pool: &Pool) -> Result<Vec<CustomEventRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.query(
        "SELECT event_id, name, description, event_type, start_date, end_date,
                enabled, bonus_attribute, point_multiplier, featured_music_ids_json,
                point_rewards_json, ranking_rewards_json, master_override_json,
                created_at, updated_at
         FROM custom_events ORDER BY event_id DESC",
    )?;
    rows.into_iter().map(map_custom_event_row).collect()
}

pub fn get_custom_event(pool: &Pool, event_id: i64) -> Result<Option<CustomEventRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT event_id, name, description, event_type, start_date, end_date,
                enabled, bonus_attribute, point_multiplier, featured_music_ids_json,
                point_rewards_json, ranking_rewards_json, master_override_json,
                created_at, updated_at
         FROM custom_events WHERE event_id = :event_id",
        params! { "event_id" => event_id },
    )?;
    row.map(map_custom_event_row).transpose()
}

pub fn set_custom_event_enabled(
    pool: &Pool,
    event_id: i64,
    enabled: bool,
    now: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE custom_events SET enabled = :enabled, updated_at = :now WHERE event_id = :event_id",
        params! { "enabled" => bool_to_i64(enabled), "now" => now, "event_id" => event_id },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM custom_events WHERE event_id = :event_id",
        params! { "event_id" => event_id },
    )?;
    Ok(exists.is_some())
}

pub fn delete_custom_event(pool: &Pool, event_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "DELETE FROM custom_events WHERE event_id = :event_id",
        params! { "event_id" => event_id },
    )?;
    let affected = tx.affected_rows();
    tx.exec_drop(
        "DELETE FROM custom_event_progress WHERE event_id = :event_id",
        params! { "event_id" => event_id },
    )?;
    tx.commit()?;
    Ok(affected > 0)
}

pub fn get_event_progress(
    pool: &Pool,
    event_id: i64,
    user_id: i64,
) -> Result<Option<CustomEventProgressRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT event_id, user_id, points, claimed_tiers_json, updated_at
         FROM custom_event_progress WHERE event_id = :event_id AND user_id = :user_id",
        params! { "event_id" => event_id, "user_id" => user_id },
    )?;
    row.map(|mut r| {
        Ok(CustomEventProgressRecord {
            event_id: col(&mut r, 0)?,
            user_id: col(&mut r, 1)?,
            points: col(&mut r, 2)?,
            claimed_tiers_json: col(&mut r, 3)?,
            updated_at: col(&mut r, 4)?,
        })
    })
    .transpose()
}

pub fn upsert_event_progress(pool: &Pool, prog: &CustomEventProgressRecord) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO custom_event_progress (event_id, user_id, points, claimed_tiers_json, updated_at)
         VALUES (:event_id, :user_id, :points, :claimed_tiers_json, :updated_at)
         ON DUPLICATE KEY UPDATE
            points = VALUES(points),
            claimed_tiers_json = VALUES(claimed_tiers_json),
            updated_at = VALUES(updated_at)",
        params! {
            "event_id" => prog.event_id,
            "user_id" => prog.user_id,
            "points" => prog.points,
            "claimed_tiers_json" => prog.claimed_tiers_json.as_str(),
            "updated_at" => prog.updated_at,
        },
    )?;
    Ok(())
}

pub fn list_event_leaderboard(
    pool: &Pool,
    event_id: i64,
) -> Result<Vec<CustomEventProgressRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT event_id, user_id, points, claimed_tiers_json, updated_at
         FROM custom_event_progress
         WHERE event_id = :event_id
         ORDER BY points DESC, updated_at ASC",
        params! { "event_id" => event_id },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(CustomEventProgressRecord {
                event_id: col(&mut r, 0)?,
                user_id: col(&mut r, 1)?,
                points: col(&mut r, 2)?,
                claimed_tiers_json: col(&mut r, 3)?,
                updated_at: col(&mut r, 4)?,
            })
        })
        .collect()
}

// ---- Web Users & Game Account Bindings ----

pub fn create_web_user(
    pool: &Pool,
    username: &str,
    display_name: &str,
    password_hash: &str,
    now: i64,
) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO web_users (username, display_name, password_hash, disabled, active_game_user_id, role, email, canonical_email, email_verified_at, created_at, updated_at)
         VALUES (:username, :display_name, :password_hash, 0, NULL, 'player', '', '', 0, :now, :now)",
        params! {
            "username" => username,
            "display_name" => display_name,
            "password_hash" => password_hash,
            "now" => now,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn get_web_user_by_id(pool: &Pool, web_user_id: i64) -> Result<Option<WebUserRow>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT web_user_id, username, display_name, password_hash, disabled, active_game_user_id, created_at, updated_at, role, email, canonical_email, email_verified_at
         FROM web_users WHERE web_user_id = :web_user_id",
        params! { "web_user_id" => web_user_id },
    )?;
    row.map(map_web_user_row).transpose()
}

pub fn get_web_user_by_username(pool: &Pool, username: &str) -> Result<Option<WebUserRow>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT web_user_id, username, display_name, password_hash, disabled, active_game_user_id, created_at, updated_at, role, email, canonical_email, email_verified_at
         FROM web_users WHERE username = :username",
        params! { "username" => username },
    )?;
    row.map(map_web_user_row).transpose()
}

pub fn get_web_user_by_canonical_email(pool: &Pool, canonical_email: &str) -> Result<Option<WebUserRow>> {
    if canonical_email.trim().is_empty() {
        return Ok(None);
    }
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT web_user_id, username, display_name, password_hash, disabled, active_game_user_id, created_at, updated_at, role, email, canonical_email, email_verified_at
         FROM web_users WHERE canonical_email = :canonical_email LIMIT 1",
        params! { "canonical_email" => canonical_email },
    )?;
    row.map(map_web_user_row).transpose()
}

pub fn update_web_user_email(
    pool: &Pool,
    web_user_id: i64,
    email: &str,
    canonical_email: &str,
    verified_at: i64,
    now: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE web_users
         SET email = :email, canonical_email = :canonical_email, email_verified_at = :verified_at, updated_at = :now
         WHERE web_user_id = :web_user_id",
        params! {
            "email" => email,
            "canonical_email" => canonical_email,
            "verified_at" => verified_at,
            "now" => now,
            "web_user_id" => web_user_id,
        },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM web_users WHERE web_user_id = :web_user_id",
        params! { "web_user_id" => web_user_id },
    )?;
    Ok(exists.is_some())
}

pub fn latest_email_code_created_at(pool: &Pool, canonical_email: &str, purpose: &str) -> Result<Option<i64>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.exec_first(
        "SELECT created_at FROM email_verification_codes
         WHERE canonical_email = :canonical_email AND purpose = :purpose
         ORDER BY id DESC LIMIT 1",
        params! { "canonical_email" => canonical_email, "purpose" => purpose },
    )?)
}

pub fn count_recent_email_codes_by_email(pool: &Pool, canonical_email: &str, since_micros: i64) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    let c: Option<i64> = conn.exec_first(
        "SELECT COUNT(*) FROM email_verification_codes
         WHERE canonical_email = :canonical_email AND created_at >= :since",
        params! { "canonical_email" => canonical_email, "since" => since_micros },
    )?;
    Ok(c.unwrap_or(0))
}

pub fn count_recent_email_codes_by_ip(pool: &Pool, client_ip: &str, since_micros: i64) -> Result<i64> {
    if client_ip.trim().is_empty() {
        return Ok(0);
    }
    let mut conn = pool.get_conn()?;
    let c: Option<i64> = conn.exec_first(
        "SELECT COUNT(*) FROM email_verification_codes
         WHERE client_ip = :client_ip AND created_at >= :since",
        params! { "client_ip" => client_ip, "since" => since_micros },
    )?;
    Ok(c.unwrap_or(0))
}

pub fn insert_email_verification_code(
    pool: &Pool,
    purpose: &str,
    email: &str,
    canonical_email: &str,
    code_hash: &str,
    client_ip: &str,
    created_at: i64,
    expires_at: i64,
) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO email_verification_codes (purpose, email, canonical_email, code_hash, client_ip, attempts, consumed, created_at, expires_at)
         VALUES (:purpose, :email, :canonical_email, :code_hash, :client_ip, 0, 0, :created_at, :expires_at)",
        params! {
            "purpose" => purpose,
            "email" => email,
            "canonical_email" => canonical_email,
            "code_hash" => code_hash,
            "client_ip" => client_ip,
            "created_at" => created_at,
            "expires_at" => expires_at,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn verify_and_consume_email_code(
    pool: &Pool,
    purpose: &str,
    canonical_email: &str,
    code_hash: &str,
    now_micros: i64,
    max_attempts: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let row: Option<(i64, String, i64, i64)> = conn.exec_first(
        "SELECT id, code_hash, attempts, expires_at
         FROM email_verification_codes
         WHERE canonical_email = :canonical_email AND purpose = :purpose AND consumed = 0
         ORDER BY id DESC LIMIT 1",
        params! { "canonical_email" => canonical_email, "purpose" => purpose },
    )?;
    let Some((id, stored_hash, attempts, expires_at)) = row else {
        return Ok(false);
    };
    if expires_at < now_micros || attempts >= max_attempts {
        return Ok(false);
    }
    if stored_hash == code_hash {
        conn.exec_drop(
            "UPDATE email_verification_codes SET consumed = 1 WHERE id = :id",
            params! { "id" => id },
        )?;
        Ok(true)
    } else {
        conn.exec_drop(
            "UPDATE email_verification_codes SET attempts = attempts + 1 WHERE id = :id",
            params! { "id" => id },
        )?;
        Ok(false)
    }
}

fn map_web_passkey_row(mut r: Row) -> Result<WebPasskeyRow> {
    let sc: i64 = col(&mut r, 5)?;
    Ok(WebPasskeyRow {
        id: col(&mut r, 0)?,
        web_user_id: col(&mut r, 1)?,
        credential_id: col(&mut r, 2)?,
        public_key_cose: col(&mut r, 3)?,
        alg: col(&mut r, 4)?,
        sign_count: sc.max(0) as u32,
        label: col(&mut r, 6)?,
        transports: col(&mut r, 7)?,
        created_at: col(&mut r, 8)?,
        last_used_at: col(&mut r, 9)?,
    })
}

pub fn insert_web_passkey(
    pool: &Pool,
    web_user_id: i64,
    credential_id: &str,
    public_key_cose: &str,
    alg: i32,
    sign_count: u32,
    label: &str,
    transports: &str,
    created_at: i64,
) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO web_passkeys (web_user_id, credential_id, public_key_cose, alg, sign_count, label, transports, created_at, last_used_at)
         VALUES (:wid, :cid, :pk, :alg, :sc, :label, :transports, :ca, 0)",
        params! {
            "wid" => web_user_id,
            "cid" => credential_id,
            "pk" => public_key_cose,
            "alg" => alg,
            "sc" => i64::from(sign_count),
            "label" => label,
            "transports" => transports,
            "ca" => created_at,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn list_web_passkeys_by_user(pool: &Pool, web_user_id: i64) -> Result<Vec<WebPasskeyRow>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT id, web_user_id, credential_id, public_key_cose, alg, sign_count, label, transports, created_at, last_used_at
         FROM web_passkeys WHERE web_user_id = :wid ORDER BY id DESC",
        params! { "wid" => web_user_id },
    )?;
    rows.into_iter().map(map_web_passkey_row).collect()
}

pub fn get_web_passkey_by_credential_id(
    pool: &Pool,
    credential_id: &str,
) -> Result<Option<WebPasskeyRow>> {
    let mut conn = pool.get_conn()?;
    let mut rows: Vec<Row> = conn.exec(
        "SELECT id, web_user_id, credential_id, public_key_cose, alg, sign_count, label, transports, created_at, last_used_at
         FROM web_passkeys WHERE credential_id = :cid LIMIT 1",
        params! { "cid" => credential_id },
    )?;
    match rows.pop() {
        Some(r) => Ok(Some(map_web_passkey_row(r)?)),
        None => Ok(None),
    }
}

pub fn update_web_passkey_usage(
    pool: &Pool,
    id: i64,
    sign_count: u32,
    last_used_at: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE web_passkeys SET sign_count = :sc, last_used_at = :lu WHERE id = :id",
        params! {
            "sc" => i64::from(sign_count),
            "lu" => last_used_at,
            "id" => id,
        },
    )?;
    Ok(())
}

pub fn delete_web_passkey(pool: &Pool, id: i64, web_user_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM web_passkeys WHERE id = :id AND web_user_id = :wid",
        params! { "id" => id, "wid" => web_user_id },
    )?;
    Ok(conn.affected_rows() > 0)
}

pub fn list_web_users(pool: &Pool) -> Result<Vec<WebUserRow>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.query(
        "SELECT web_user_id, username, display_name, password_hash, disabled, active_game_user_id, created_at, updated_at, role, email, canonical_email, email_verified_at
         FROM web_users ORDER BY web_user_id ASC",
    )?;
    rows.into_iter().map(map_web_user_row).collect()
}

pub fn has_any_web_user(pool: &Pool) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let exists: Option<i64> = conn.query_first("SELECT 1 FROM web_users LIMIT 1")?;
    Ok(exists.is_some())
}

pub fn set_web_user_role(pool: &Pool, web_user_id: i64, role: &str) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE web_users SET role = :role WHERE web_user_id = :web_user_id",
        params! { "role" => role, "web_user_id" => web_user_id },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM web_users WHERE web_user_id = :web_user_id",
        params! { "web_user_id" => web_user_id },
    )?;
    Ok(exists.is_some())
}

pub fn update_web_user_profile(
    pool: &Pool,
    web_user_id: i64,
    display_name: &str,
    now: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE web_users SET display_name = :display_name, updated_at = :now WHERE web_user_id = :web_user_id",
        params! { "display_name" => display_name, "now" => now, "web_user_id" => web_user_id },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM web_users WHERE web_user_id = :web_user_id",
        params! { "web_user_id" => web_user_id },
    )?;
    Ok(exists.is_some())
}

pub fn update_web_user_password(
    pool: &Pool,
    web_user_id: i64,
    password_hash: &str,
    now: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE web_users SET password_hash = :password_hash, updated_at = :now WHERE web_user_id = :web_user_id",
        params! { "password_hash" => password_hash, "now" => now, "web_user_id" => web_user_id },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM web_users WHERE web_user_id = :web_user_id",
        params! { "web_user_id" => web_user_id },
    )?;
    Ok(exists.is_some())
}

pub fn set_web_user_disabled(
    pool: &Pool,
    web_user_id: i64,
    disabled: bool,
    now: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE web_users SET disabled = :disabled, updated_at = :now WHERE web_user_id = :web_user_id",
        params! { "disabled" => bool_to_i64(disabled), "now" => now, "web_user_id" => web_user_id },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM web_users WHERE web_user_id = :web_user_id",
        params! { "web_user_id" => web_user_id },
    )?;
    Ok(exists.is_some())
}

pub fn set_web_user_active_game(
    pool: &Pool,
    web_user_id: i64,
    game_user_id: Option<i64>,
    now: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE web_users SET active_game_user_id = :game_user_id, updated_at = :now WHERE web_user_id = :web_user_id",
        params! { "game_user_id" => game_user_id, "now" => now, "web_user_id" => web_user_id },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM web_users WHERE web_user_id = :web_user_id",
        params! { "web_user_id" => web_user_id },
    )?;
    Ok(exists.is_some())
}

pub fn bind_web_user_game_account(
    pool: &Pool,
    web_user_id: i64,
    game_user_id: i64,
    now: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    let existing_for_web: Option<i64> = tx.exec_first(
        "SELECT game_user_id FROM web_user_game_bindings WHERE web_user_id = :web_user_id LIMIT 1",
        params! { "web_user_id" => web_user_id },
    )?;
    if let Some(existing_gid) = existing_for_web {
        if existing_gid == game_user_id {
            tx.exec_drop(
                "UPDATE web_users SET active_game_user_id = :game_user_id, updated_at = :now WHERE web_user_id = :web_user_id",
                params! { "game_user_id" => game_user_id, "now" => now, "web_user_id" => web_user_id },
            )?;
            tx.commit()?;
            return Ok(());
        }
        anyhow::bail!("each web user can only own one game account");
    }
    let existing_for_game: Option<i64> = tx.exec_first(
        "SELECT web_user_id FROM web_user_game_bindings WHERE game_user_id = :game_user_id LIMIT 1",
        params! { "game_user_id" => game_user_id },
    )?;
    if let Some(existing_wid) = existing_for_game {
        if existing_wid != web_user_id {
            anyhow::bail!("this game account is already bound to another web user");
        }
    }
    tx.exec_drop(
        "INSERT INTO web_user_game_bindings (web_user_id, game_user_id, bound_at)
         VALUES (:web_user_id, :game_user_id, :now)",
        params! { "web_user_id" => web_user_id, "game_user_id" => game_user_id, "now" => now },
    )?;
    tx.exec_drop(
        "UPDATE web_users
         SET active_game_user_id = :game_user_id, updated_at = :now
         WHERE web_user_id = :web_user_id",
        params! { "game_user_id" => game_user_id, "now" => now, "web_user_id" => web_user_id },
    )?;
    tx.commit()?;
    Ok(())
}

pub fn switch_web_user_active_game(
    pool: &Pool,
    web_user_id: i64,
    game_user_id: i64,
    now: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let bound: Option<i64> = conn.exec_first(
        "SELECT 1 FROM web_user_game_bindings WHERE web_user_id = :web_user_id AND game_user_id = :game_user_id",
        params! { "web_user_id" => web_user_id, "game_user_id" => game_user_id },
    )?;
    if bound.is_none() {
        return Ok(false);
    }
    conn.exec_drop(
        "UPDATE web_users SET active_game_user_id = :game_user_id, updated_at = :now WHERE web_user_id = :web_user_id",
        params! { "game_user_id" => game_user_id, "now" => now, "web_user_id" => web_user_id },
    )?;
    if conn.affected_rows() > 0 {
        return Ok(true);
    }
    let exists: Option<i64> = conn.exec_first(
        "SELECT 1 FROM web_users WHERE web_user_id = :web_user_id",
        params! { "web_user_id" => web_user_id },
    )?;
    Ok(exists.is_some())
}

pub fn unbind_web_user_game_account(
    pool: &Pool,
    web_user_id: i64,
    game_user_id: i64,
    now: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "DELETE FROM web_user_game_bindings WHERE web_user_id = :web_user_id AND game_user_id = :game_user_id",
        params! { "web_user_id" => web_user_id, "game_user_id" => game_user_id },
    )?;
    let affected = tx.affected_rows();
    if affected > 0 {
        let current_active: Option<i64> = tx
            .exec_first::<Option<i64>, _, _>(
                "SELECT active_game_user_id FROM web_users WHERE web_user_id = :web_user_id",
                params! { "web_user_id" => web_user_id },
            )?
            .flatten();
        if current_active == Some(game_user_id) {
            let fallback: Option<i64> = tx.exec_first(
                "SELECT game_user_id FROM web_user_game_bindings
                 WHERE web_user_id = :web_user_id ORDER BY bound_at ASC LIMIT 1",
                params! { "web_user_id" => web_user_id },
            )?;
            tx.exec_drop(
                "UPDATE web_users SET active_game_user_id = :fallback, updated_at = :now WHERE web_user_id = :web_user_id",
                params! { "fallback" => fallback, "now" => now, "web_user_id" => web_user_id },
            )?;
        }
    }
    tx.commit()?;
    Ok(affected > 0)
}

pub fn list_web_user_bindings(pool: &Pool, web_user_id: i64) -> Result<Vec<WebUserGameBindingRow>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<(i64, i64, i64)> = conn.exec(
        "SELECT web_user_id, game_user_id, bound_at
         FROM web_user_game_bindings
         WHERE web_user_id = :web_user_id
         ORDER BY bound_at ASC",
        params! { "web_user_id" => web_user_id },
    )?;
    Ok(rows
        .into_iter()
        .map(|(web_user_id, game_user_id, bound_at)| WebUserGameBindingRow {
            web_user_id,
            game_user_id,
            bound_at,
        })
        .collect())
}

pub fn get_binding_owner(pool: &Pool, game_user_id: i64) -> Result<Option<i64>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.exec_first(
        "SELECT web_user_id FROM web_user_game_bindings WHERE game_user_id = :game_user_id",
        params! { "game_user_id" => game_user_id },
    )?)
}

// ---- Announcements ----

pub fn upsert_announcement(pool: &Pool, rec: &AnnouncementRecord) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    if rec.id > 0 {
        let exists: Option<i64> = conn.exec_first(
            "SELECT 1 FROM announcements WHERE id = :id",
            params! { "id" => rec.id },
        )?;
        if exists.is_some() {
            conn.exec_drop(
                "UPDATE announcements SET
                    title = :title, body = :body, banner_path = :banner_path,
                    notification_tab_category = :notification_tab_category,
                    notification_category = :notification_category,
                    is_confirmation = :is_confirmation, sort_order = :sort_order, enabled = :enabled,
                    posting_at = :posting_at, last_updated_at = :last_updated_at,
                    start_at = :start_at, end_at = :end_at, updated_at = :updated_at
                 WHERE id = :id",
                params! {
                    "title" => rec.title.as_str(),
                    "body" => rec.body.as_str(),
                    "banner_path" => rec.banner_path.as_str(),
                    "notification_tab_category" => rec.notification_tab_category,
                    "notification_category" => rec.notification_category,
                    "is_confirmation" => bool_to_i64(rec.is_confirmation),
                    "sort_order" => rec.sort_order,
                    "enabled" => bool_to_i64(rec.enabled),
                    "posting_at" => rec.posting_at.as_str(),
                    "last_updated_at" => rec.last_updated_at.as_str(),
                    "start_at" => rec.start_at.as_str(),
                    "end_at" => rec.end_at.as_str(),
                    "updated_at" => rec.updated_at,
                    "id" => rec.id,
                },
            )?;
            return Ok(rec.id);
        }
    }
    conn.exec_drop(
        "INSERT INTO announcements (
            title, body, banner_path, notification_tab_category, notification_category,
            is_confirmation, sort_order, enabled, posting_at, last_updated_at,
            start_at, end_at, created_at, updated_at
         ) VALUES (
            :title, :body, :banner_path, :notification_tab_category, :notification_category,
            :is_confirmation, :sort_order, :enabled, :posting_at, :last_updated_at,
            :start_at, :end_at, :created_at, :updated_at
         )",
        params! {
            "title" => rec.title.as_str(),
            "body" => rec.body.as_str(),
            "banner_path" => rec.banner_path.as_str(),
            "notification_tab_category" => rec.notification_tab_category,
            "notification_category" => rec.notification_category,
            "is_confirmation" => bool_to_i64(rec.is_confirmation),
            "sort_order" => rec.sort_order,
            "enabled" => bool_to_i64(rec.enabled),
            "posting_at" => rec.posting_at.as_str(),
            "last_updated_at" => rec.last_updated_at.as_str(),
            "start_at" => rec.start_at.as_str(),
            "end_at" => rec.end_at.as_str(),
            "created_at" => rec.created_at,
            "updated_at" => rec.updated_at,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn list_announcements(pool: &Pool, only_enabled: bool) -> Result<Vec<AnnouncementRecord>> {
    let mut conn = pool.get_conn()?;
    let sql = if only_enabled {
        "SELECT id, title, body, banner_path, notification_tab_category, notification_category,
                is_confirmation, sort_order, enabled, posting_at, last_updated_at,
                start_at, end_at, created_at, updated_at
         FROM announcements WHERE enabled = 1 ORDER BY sort_order ASC, id DESC"
    } else {
        "SELECT id, title, body, banner_path, notification_tab_category, notification_category,
                is_confirmation, sort_order, enabled, posting_at, last_updated_at,
                start_at, end_at, created_at, updated_at
         FROM announcements ORDER BY sort_order ASC, id DESC"
    };
    let rows: Vec<Row> = conn.query(sql)?;
    rows.into_iter().map(map_announcement_row).collect()
}

pub fn get_announcement(pool: &Pool, id: i64) -> Result<Option<AnnouncementRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT id, title, body, banner_path, notification_tab_category, notification_category,
                is_confirmation, sort_order, enabled, posting_at, last_updated_at,
                start_at, end_at, created_at, updated_at
         FROM announcements WHERE id = :id",
        params! { "id" => id },
    )?;
    row.map(map_announcement_row).transpose()
}

pub fn delete_announcement(pool: &Pool, id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM announcements WHERE id = :id",
        params! { "id" => id },
    )?;
    Ok(conn.affected_rows() > 0)
}

// ---- Login Bonuses ----

pub fn upsert_login_bonus(pool: &Pool, rec: &LoginBonusRecord) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    if rec.login_bonus_id > 0 {
        let exists: Option<i64> = conn.exec_first(
            "SELECT 1 FROM login_bonuses WHERE login_bonus_id = :login_bonus_id",
            params! { "login_bonus_id" => rec.login_bonus_id },
        )?;
        if exists.is_some() {
            conn.exec_drop(
                "UPDATE login_bonuses SET
                    title = :title, bonus_type = :bonus_type, layout_type = :layout_type,
                    start_date = :start_date, end_date = :end_date,
                    message_template = :message_template, background_image_path = :background_image_path,
                    cardboard_image_path = :cardboard_image_path, logo_image_path = :logo_image_path,
                    total_days = :total_days, is_loop = :is_loop, sort_order = :sort_order,
                    details_json = :details_json, navigation_spine_id = :navigation_spine_id,
                    voice_asset_id = :voice_asset_id, send_to_inbox = :send_to_inbox,
                    enabled = :enabled, updated_at = :updated_at
                 WHERE login_bonus_id = :login_bonus_id",
                params! {
                    "title" => rec.title.as_str(),
                    "bonus_type" => rec.bonus_type,
                    "layout_type" => rec.layout_type,
                    "start_date" => rec.start_date.as_str(),
                    "end_date" => rec.end_date.as_str(),
                    "message_template" => rec.message_template.as_str(),
                    "background_image_path" => rec.background_image_path.as_str(),
                    "cardboard_image_path" => rec.cardboard_image_path.as_str(),
                    "logo_image_path" => rec.logo_image_path.as_str(),
                    "total_days" => rec.total_days,
                    "is_loop" => bool_to_i64(rec.is_loop),
                    "sort_order" => rec.sort_order,
                    "details_json" => rec.details_json.as_str(),
                    "navigation_spine_id" => rec.navigation_spine_id.as_str(),
                    "voice_asset_id" => rec.voice_asset_id.as_str(),
                    "send_to_inbox" => bool_to_i64(rec.send_to_inbox),
                    "enabled" => bool_to_i64(rec.enabled),
                    "updated_at" => rec.updated_at,
                    "login_bonus_id" => rec.login_bonus_id,
                },
            )?;
            return Ok(rec.login_bonus_id);
        }
    }
    conn.exec_drop(
        "INSERT INTO login_bonuses (
            title, bonus_type, layout_type, start_date, end_date,
            message_template, background_image_path, cardboard_image_path,
            logo_image_path, total_days, is_loop, sort_order,
            details_json, navigation_spine_id, voice_asset_id,
            send_to_inbox, enabled, created_at, updated_at
         ) VALUES (
            :title, :bonus_type, :layout_type, :start_date, :end_date,
            :message_template, :background_image_path, :cardboard_image_path,
            :logo_image_path, :total_days, :is_loop, :sort_order,
            :details_json, :navigation_spine_id, :voice_asset_id,
            :send_to_inbox, :enabled, :created_at, :updated_at
         )",
        params! {
            "title" => rec.title.as_str(),
            "bonus_type" => rec.bonus_type,
            "layout_type" => rec.layout_type,
            "start_date" => rec.start_date.as_str(),
            "end_date" => rec.end_date.as_str(),
            "message_template" => rec.message_template.as_str(),
            "background_image_path" => rec.background_image_path.as_str(),
            "cardboard_image_path" => rec.cardboard_image_path.as_str(),
            "logo_image_path" => rec.logo_image_path.as_str(),
            "total_days" => rec.total_days,
            "is_loop" => bool_to_i64(rec.is_loop),
            "sort_order" => rec.sort_order,
            "details_json" => rec.details_json.as_str(),
            "navigation_spine_id" => rec.navigation_spine_id.as_str(),
            "voice_asset_id" => rec.voice_asset_id.as_str(),
            "send_to_inbox" => bool_to_i64(rec.send_to_inbox),
            "enabled" => bool_to_i64(rec.enabled),
            "created_at" => rec.created_at,
            "updated_at" => rec.updated_at,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn list_login_bonuses(pool: &Pool, only_enabled: bool) -> Result<Vec<LoginBonusRecord>> {
    let mut conn = pool.get_conn()?;
    let sql = if only_enabled {
        "SELECT login_bonus_id, title, bonus_type, layout_type, start_date, end_date,
                message_template, background_image_path, cardboard_image_path, logo_image_path,
                total_days, is_loop, sort_order, details_json, navigation_spine_id, voice_asset_id,
                send_to_inbox, enabled, created_at, updated_at
         FROM login_bonuses WHERE enabled = 1 ORDER BY sort_order ASC, login_bonus_id ASC"
    } else {
        "SELECT login_bonus_id, title, bonus_type, layout_type, start_date, end_date,
                message_template, background_image_path, cardboard_image_path, logo_image_path,
                total_days, is_loop, sort_order, details_json, navigation_spine_id, voice_asset_id,
                send_to_inbox, enabled, created_at, updated_at
         FROM login_bonuses ORDER BY sort_order ASC, login_bonus_id ASC"
    };
    let rows: Vec<Row> = conn.query(sql)?;
    rows.into_iter().map(map_login_bonus_row).collect()
}

pub fn get_login_bonus(pool: &Pool, login_bonus_id: i64) -> Result<Option<LoginBonusRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT login_bonus_id, title, bonus_type, layout_type, start_date, end_date,
                message_template, background_image_path, cardboard_image_path, logo_image_path,
                total_days, is_loop, sort_order, details_json, navigation_spine_id, voice_asset_id,
                send_to_inbox, enabled, created_at, updated_at
         FROM login_bonuses WHERE login_bonus_id = :login_bonus_id",
        params! { "login_bonus_id" => login_bonus_id },
    )?;
    row.map(map_login_bonus_row).transpose()
}

pub fn delete_login_bonus(pool: &Pool, login_bonus_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "DELETE FROM login_bonuses WHERE login_bonus_id = :login_bonus_id",
        params! { "login_bonus_id" => login_bonus_id },
    )?;
    let affected = tx.affected_rows();
    tx.exec_drop(
        "DELETE FROM user_login_bonus_progress WHERE login_bonus_id = :login_bonus_id",
        params! { "login_bonus_id" => login_bonus_id },
    )?;
    tx.commit()?;
    Ok(affected > 0)
}

pub fn get_user_login_bonus_progress(
    pool: &Pool,
    user_id: i64,
    login_bonus_id: i64,
) -> Result<Option<UserLoginBonusProgressRow>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT user_id, login_bonus_id, current_login_count, last_claimed_reset_micros, updated_at
         FROM user_login_bonus_progress
         WHERE user_id = :user_id AND login_bonus_id = :login_bonus_id",
        params! { "user_id" => user_id, "login_bonus_id" => login_bonus_id },
    )?;
    row.map(|mut r| {
        Ok(UserLoginBonusProgressRow {
            user_id: col(&mut r, 0)?,
            login_bonus_id: col(&mut r, 1)?,
            current_login_count: col(&mut r, 2)?,
            last_claimed_reset_micros: col(&mut r, 3)?,
            updated_at: col(&mut r, 4)?,
        })
    })
    .transpose()
}

pub fn upsert_user_login_bonus_progress(
    pool: &Pool,
    prog: &UserLoginBonusProgressRow,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO user_login_bonus_progress (
            user_id, login_bonus_id, current_login_count, last_claimed_reset_micros, updated_at
         ) VALUES (
            :user_id, :login_bonus_id, :current_login_count, :last_claimed_reset_micros, :updated_at
         )
         ON DUPLICATE KEY UPDATE
            current_login_count = VALUES(current_login_count),
            last_claimed_reset_micros = VALUES(last_claimed_reset_micros),
            updated_at = VALUES(updated_at)",
        params! {
            "user_id" => prog.user_id,
            "login_bonus_id" => prog.login_bonus_id,
            "current_login_count" => prog.current_login_count,
            "last_claimed_reset_micros" => prog.last_claimed_reset_micros,
            "updated_at" => prog.updated_at,
        },
    )?;
    Ok(())
}

// ---- CDKeys ----

pub fn upsert_cdkey(pool: &Pool, rec: &CdkeyRecord) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO cdkeys (
            code, title, description, rewards_json, max_uses, used_count,
            per_user_limit, expires_at, enabled, created_at, updated_at
         ) VALUES (
            :code, :title, :description, :rewards_json, :max_uses, :used_count,
            :per_user_limit, :expires_at, :enabled, :created_at, :updated_at
         )
         ON DUPLICATE KEY UPDATE
            title = VALUES(title),
            description = VALUES(description),
            rewards_json = VALUES(rewards_json),
            max_uses = VALUES(max_uses),
            per_user_limit = VALUES(per_user_limit),
            expires_at = VALUES(expires_at),
            enabled = VALUES(enabled),
            updated_at = VALUES(updated_at)",
        params! {
            "code" => rec.code.as_str(),
            "title" => rec.title.as_str(),
            "description" => rec.description.as_str(),
            "rewards_json" => rec.rewards_json.as_str(),
            "max_uses" => rec.max_uses,
            "used_count" => rec.used_count,
            "per_user_limit" => rec.per_user_limit,
            "expires_at" => rec.expires_at,
            "enabled" => bool_to_i64(rec.enabled),
            "created_at" => rec.created_at,
            "updated_at" => rec.updated_at,
        },
    )?;
    Ok(())
}

pub fn get_cdkey(pool: &Pool, code: &str) -> Result<Option<CdkeyRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT code, title, description, rewards_json, max_uses, used_count,
                per_user_limit, expires_at, enabled, created_at, updated_at
         FROM cdkeys WHERE code = :code",
        params! { "code" => code },
    )?;
    row.map(map_cdkey_row).transpose()
}

pub fn list_cdkeys(pool: &Pool) -> Result<Vec<CdkeyRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.query(
        "SELECT code, title, description, rewards_json, max_uses, used_count,
                per_user_limit, expires_at, enabled, created_at, updated_at
         FROM cdkeys ORDER BY created_at DESC",
    )?;
    rows.into_iter().map(map_cdkey_row).collect()
}

pub fn delete_cdkey(pool: &Pool, code: &str) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "DELETE FROM cdkeys WHERE code = :code",
        params! { "code" => code },
    )?;
    let affected = tx.affected_rows();
    tx.exec_drop(
        "DELETE FROM cdkey_redemptions WHERE code = :code",
        params! { "code" => code },
    )?;
    tx.commit()?;
    Ok(affected > 0)
}

pub fn redeem_cdkey_atomic(
    pool: &Pool,
    code: &str,
    user_id: i64,
    now: i64,
) -> Result<CdkeyRecord> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    let row: Option<Row> = tx.exec_first(
        "SELECT code, title, description, rewards_json, max_uses, used_count,
                per_user_limit, expires_at, enabled, created_at, updated_at
         FROM cdkeys WHERE code = :code FOR UPDATE",
        params! { "code" => code },
    )?;
    let rec = row
        .map(map_cdkey_row)
        .transpose()?
        .ok_or_else(|| anyhow::anyhow!("CDKey not found"))?;
    if !rec.enabled {
        anyhow::bail!("CDKey is disabled");
    }
    if rec.expires_at > 0 && now > rec.expires_at {
        anyhow::bail!("CDKey has expired");
    }
    if rec.max_uses > 0 && rec.used_count >= rec.max_uses {
        anyhow::bail!("CDKey usage limit reached");
    }
    let user_count: i64 = tx
        .exec_first(
            "SELECT COUNT(*) FROM cdkey_redemptions WHERE code = :code AND user_id = :user_id",
            params! { "code" => code, "user_id" => user_id },
        )?
        .unwrap_or(0);
    if rec.per_user_limit > 0 && user_count >= rec.per_user_limit {
        anyhow::bail!("CDKey already redeemed by this user");
    }
    tx.exec_drop(
        "UPDATE cdkeys SET used_count = used_count + 1, updated_at = :now WHERE code = :code",
        params! { "now" => now, "code" => code },
    )?;
    tx.exec_drop(
        "INSERT INTO cdkey_redemptions (code, user_id, redeemed_at) VALUES (:code, :user_id, :now)",
        params! { "code" => code, "user_id" => user_id, "now" => now },
    )?;
    tx.commit()?;
    let mut updated = rec;
    updated.used_count += 1;
    updated.updated_at = now;
    Ok(updated)
}

pub fn list_cdkey_redemptions(pool: &Pool, code: &str) -> Result<Vec<CdkeyRedemptionRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT id, code, user_id, redeemed_at
         FROM cdkey_redemptions WHERE code = :code ORDER BY redeemed_at DESC",
        params! { "code" => code },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(CdkeyRedemptionRecord {
                id: col(&mut r, 0)?,
                code: col(&mut r, 1)?,
                user_id: col(&mut r, 2)?,
                redeemed_at: col(&mut r, 3)?,
            })
        })
        .collect()
}

// ---- Web Shop Offers & Claims ----

pub fn upsert_web_shop_offer(pool: &Pool, rec: &WebShopOfferRecord) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    if rec.offer_id > 0 {
        let exists: Option<i64> = conn.exec_first(
            "SELECT 1 FROM web_shop_offers WHERE offer_id = :offer_id",
            params! { "offer_id" => rec.offer_id },
        )?;
        if exists.is_some() {
            conn.exec_drop(
                "UPDATE web_shop_offers SET
                    title = :title, description = :description, category = :category,
                    price_label = :price_label,
                    jewel_shop_item_master_id = :jewel_shop_item_master_id,
                    rewards_json = :rewards_json, max_claims_per_user = :max_claims_per_user,
                    enabled = :enabled, sort_order = :sort_order, updated_at = :updated_at
                 WHERE offer_id = :offer_id",
                params! {
                    "title" => rec.title.as_str(),
                    "description" => rec.description.as_str(),
                    "category" => rec.category.as_str(),
                    "price_label" => rec.price_label.as_str(),
                    "jewel_shop_item_master_id" => rec.jewel_shop_item_master_id,
                    "rewards_json" => rec.rewards_json.as_str(),
                    "max_claims_per_user" => rec.max_claims_per_user,
                    "enabled" => bool_to_i64(rec.enabled),
                    "sort_order" => rec.sort_order,
                    "updated_at" => rec.updated_at,
                    "offer_id" => rec.offer_id,
                },
            )?;
            return Ok(rec.offer_id);
        }
    }
    conn.exec_drop(
        "INSERT INTO web_shop_offers (
            title, description, category, price_label, jewel_shop_item_master_id,
            rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
         ) VALUES (
            :title, :description, :category, :price_label, :jewel_shop_item_master_id,
            :rewards_json, :max_claims_per_user, :enabled, :sort_order, :created_at, :updated_at
         )",
        params! {
            "title" => rec.title.as_str(),
            "description" => rec.description.as_str(),
            "category" => rec.category.as_str(),
            "price_label" => rec.price_label.as_str(),
            "jewel_shop_item_master_id" => rec.jewel_shop_item_master_id,
            "rewards_json" => rec.rewards_json.as_str(),
            "max_claims_per_user" => rec.max_claims_per_user,
            "enabled" => bool_to_i64(rec.enabled),
            "sort_order" => rec.sort_order,
            "created_at" => rec.created_at,
            "updated_at" => rec.updated_at,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn list_web_shop_offers(pool: &Pool, only_enabled: bool) -> Result<Vec<WebShopOfferRecord>> {
    let mut conn = pool.get_conn()?;
    let sql = if only_enabled {
        "SELECT offer_id, title, description, category, price_label, jewel_shop_item_master_id,
                rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
         FROM web_shop_offers WHERE enabled = 1 ORDER BY sort_order ASC, offer_id ASC"
    } else {
        "SELECT offer_id, title, description, category, price_label, jewel_shop_item_master_id,
                rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
         FROM web_shop_offers ORDER BY sort_order ASC, offer_id ASC"
    };
    let rows: Vec<Row> = conn.query(sql)?;
    rows.into_iter().map(map_web_shop_offer_row).collect()
}

pub fn get_web_shop_offer(pool: &Pool, offer_id: i64) -> Result<Option<WebShopOfferRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT offer_id, title, description, category, price_label, jewel_shop_item_master_id,
                rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
         FROM web_shop_offers WHERE offer_id = :offer_id",
        params! { "offer_id" => offer_id },
    )?;
    row.map(map_web_shop_offer_row).transpose()
}

pub fn delete_web_shop_offer(pool: &Pool, offer_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "DELETE FROM web_shop_offers WHERE offer_id = :offer_id",
        params! { "offer_id" => offer_id },
    )?;
    let affected = tx.affected_rows();
    tx.exec_drop(
        "DELETE FROM web_shop_claims WHERE offer_id = :offer_id",
        params! { "offer_id" => offer_id },
    )?;
    tx.commit()?;
    Ok(affected > 0)
}

pub fn count_web_shop_claims(pool: &Pool, offer_id: i64, user_id: i64) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    Ok(conn
        .exec_first(
            "SELECT COUNT(*) FROM web_shop_claims WHERE offer_id = :offer_id AND user_id = :user_id",
            params! { "offer_id" => offer_id, "user_id" => user_id },
        )?
        .unwrap_or(0))
}

pub fn record_web_shop_claim_atomic(
    pool: &Pool,
    offer_id: i64,
    user_id: i64,
    web_user_id: Option<i64>,
    now: i64,
) -> Result<WebShopOfferRecord> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    let row: Option<Row> = tx.exec_first(
        "SELECT offer_id, title, description, category, price_label, jewel_shop_item_master_id,
                rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
         FROM web_shop_offers WHERE offer_id = :offer_id FOR UPDATE",
        params! { "offer_id" => offer_id },
    )?;
    let offer = row
        .map(map_web_shop_offer_row)
        .transpose()?
        .ok_or_else(|| anyhow::anyhow!("Offer not found"))?;
    if !offer.enabled {
        anyhow::bail!("Offer is disabled");
    }
    let cnt: i64 = tx
        .exec_first(
            "SELECT COUNT(*) FROM web_shop_claims WHERE offer_id = :offer_id AND user_id = :user_id",
            params! { "offer_id" => offer_id, "user_id" => user_id },
        )?
        .unwrap_or(0);
    if offer.max_claims_per_user > 0 && cnt >= offer.max_claims_per_user {
        anyhow::bail!("Claim limit reached for this offer");
    }
    tx.exec_drop(
        "INSERT INTO web_shop_claims (offer_id, user_id, web_user_id, claimed_at)
         VALUES (:offer_id, :user_id, :web_user_id, :now)",
        params! {
            "offer_id" => offer_id,
            "user_id" => user_id,
            "web_user_id" => web_user_id,
            "now" => now,
        },
    )?;
    tx.commit()?;
    Ok(offer)
}

pub fn list_web_shop_claims_for_user(
    pool: &Pool,
    user_id: i64,
) -> Result<Vec<WebShopClaimRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT id, offer_id, user_id, web_user_id, claimed_at
         FROM web_shop_claims WHERE user_id = :user_id ORDER BY claimed_at DESC",
        params! { "user_id" => user_id },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(WebShopClaimRecord {
                id: col(&mut r, 0)?,
                offer_id: col(&mut r, 1)?,
                user_id: col(&mut r, 2)?,
                web_user_id: col(&mut r, 3)?,
                claimed_at: col(&mut r, 4)?,
            })
        })
        .collect()
}

// ---- Gacha Histories & User State ----

pub fn add_gacha_history(
    pool: &Pool,
    user_id: i64,
    gacha_master_id: i64,
    draw_count: i64,
    results_json: &str,
    now: i64,
) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO gacha_histories (user_id, gacha_master_id, draw_count, results_json, created_at)
         VALUES (:user_id, :gacha_master_id, :draw_count, :results_json, :now)",
        params! {
            "user_id" => user_id,
            "gacha_master_id" => gacha_master_id,
            "draw_count" => draw_count,
            "results_json" => results_json,
            "now" => now,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn list_gacha_histories(
    pool: &Pool,
    user_id: i64,
    limit: usize,
) -> Result<Vec<GachaHistoryRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT id, user_id, gacha_master_id, draw_count, results_json, created_at
         FROM gacha_histories WHERE user_id = :user_id
         ORDER BY created_at DESC, id DESC LIMIT :limit",
        params! { "user_id" => user_id, "limit" => limit as u64 },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(GachaHistoryRecord {
                id: col(&mut r, 0)?,
                user_id: col(&mut r, 1)?,
                gacha_master_id: col(&mut r, 2)?,
                draw_count: col(&mut r, 3)?,
                results_json: col(&mut r, 4)?,
                created_at: col(&mut r, 5)?,
            })
        })
        .collect()
}

pub fn get_gacha_user_state(
    pool: &Pool,
    user_id: i64,
    gacha_master_id: i64,
) -> Result<Option<GachaUserStateRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT user_id, gacha_master_id, total_draws, pity_count, exchange_points,
                daily_free_used_at, reroll_results_json, selected_things_json, updated_at
         FROM gacha_user_state
         WHERE user_id = :user_id AND gacha_master_id = :gacha_master_id",
        params! { "user_id" => user_id, "gacha_master_id" => gacha_master_id },
    )?;
    row.map(|mut r| {
        Ok(GachaUserStateRecord {
            user_id: col(&mut r, 0)?,
            gacha_master_id: col(&mut r, 1)?,
            total_draws: col(&mut r, 2)?,
            pity_count: col(&mut r, 3)?,
            exchange_points: col(&mut r, 4)?,
            daily_free_used_at: col(&mut r, 5)?,
            reroll_results_json: col(&mut r, 6)?,
            selected_things_json: col(&mut r, 7)?,
            updated_at: col(&mut r, 8)?,
        })
    })
    .transpose()
}

pub fn upsert_gacha_user_state(pool: &Pool, st: &GachaUserStateRecord) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO gacha_user_state (
            user_id, gacha_master_id, total_draws, pity_count, exchange_points,
            daily_free_used_at, reroll_results_json, selected_things_json, updated_at
         ) VALUES (
            :user_id, :gacha_master_id, :total_draws, :pity_count, :exchange_points,
            :daily_free_used_at, :reroll_results_json, :selected_things_json, :updated_at
         )
         ON DUPLICATE KEY UPDATE
            total_draws = VALUES(total_draws),
            pity_count = VALUES(pity_count),
            exchange_points = VALUES(exchange_points),
            daily_free_used_at = VALUES(daily_free_used_at),
            reroll_results_json = VALUES(reroll_results_json),
            selected_things_json = VALUES(selected_things_json),
            updated_at = VALUES(updated_at)",
        params! {
            "user_id" => st.user_id,
            "gacha_master_id" => st.gacha_master_id,
            "total_draws" => st.total_draws,
            "pity_count" => st.pity_count,
            "exchange_points" => st.exchange_points,
            "daily_free_used_at" => st.daily_free_used_at,
            "reroll_results_json" => st.reroll_results_json.as_str(),
            "selected_things_json" => st.selected_things_json.as_str(),
            "updated_at" => st.updated_at,
        },
    )?;
    Ok(())
}

// ---- League Seasons & Scores ----

pub fn upsert_league_season(pool: &Pool, rec: &LeagueSeasonRecord) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    if rec.season_id > 0 {
        let exists: Option<i64> = conn.exec_first(
            "SELECT 1 FROM league_seasons WHERE season_id = :season_id",
            params! { "season_id" => rec.season_id },
        )?;
        if exists.is_some() {
            conn.exec_drop(
                "UPDATE league_seasons SET
                    title = :title, start_date = :start_date, end_date = :end_date,
                    featured_music_ids_json = :featured_music_ids_json,
                    enabled = :enabled, updated_at = :updated_at
                 WHERE season_id = :season_id",
                params! {
                    "title" => rec.title.as_str(),
                    "start_date" => rec.start_date.as_str(),
                    "end_date" => rec.end_date.as_str(),
                    "featured_music_ids_json" => rec.featured_music_ids_json.as_str(),
                    "enabled" => bool_to_i64(rec.enabled),
                    "updated_at" => rec.updated_at,
                    "season_id" => rec.season_id,
                },
            )?;
            return Ok(rec.season_id);
        }
    }
    conn.exec_drop(
        "INSERT INTO league_seasons (
            title, start_date, end_date, featured_music_ids_json, enabled, created_at, updated_at
         ) VALUES (
            :title, :start_date, :end_date, :featured_music_ids_json, :enabled, :created_at, :updated_at
         )",
        params! {
            "title" => rec.title.as_str(),
            "start_date" => rec.start_date.as_str(),
            "end_date" => rec.end_date.as_str(),
            "featured_music_ids_json" => rec.featured_music_ids_json.as_str(),
            "enabled" => bool_to_i64(rec.enabled),
            "created_at" => rec.created_at,
            "updated_at" => rec.updated_at,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn list_league_seasons(pool: &Pool) -> Result<Vec<LeagueSeasonRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.query(
        "SELECT season_id, title, start_date, end_date, featured_music_ids_json, enabled, created_at, updated_at
         FROM league_seasons ORDER BY season_id DESC",
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(LeagueSeasonRecord {
                season_id: col(&mut r, 0)?,
                title: col(&mut r, 1)?,
                start_date: col(&mut r, 2)?,
                end_date: col(&mut r, 3)?,
                featured_music_ids_json: col(&mut r, 4)?,
                enabled: opt_i64_to_bool(col(&mut r, 5)?),
                created_at: col(&mut r, 6)?,
                updated_at: col(&mut r, 7)?,
            })
        })
        .collect()
}

pub fn upsert_league_score(pool: &Pool, rec: &LeagueScoreRecord) -> Result<()> {
    let mut conn = pool.get_conn()?;
    // Keep party_json assignment before score assignment so `score` references the old row value
    conn.exec_drop(
        "INSERT INTO league_scores (
            season_id, user_id, music_master_id, score, league_class, party_json, updated_at
         ) VALUES (
            :season_id, :user_id, :music_master_id, :score, :league_class, :party_json, :updated_at
         )
         ON DUPLICATE KEY UPDATE
            party_json = IF(VALUES(score) >= score, VALUES(party_json), party_json),
            score = GREATEST(score, VALUES(score)),
            league_class = VALUES(league_class),
            updated_at = VALUES(updated_at)",
        params! {
            "season_id" => rec.season_id,
            "user_id" => rec.user_id,
            "music_master_id" => rec.music_master_id,
            "score" => rec.score,
            "league_class" => rec.league_class,
            "party_json" => rec.party_json.as_str(),
            "updated_at" => rec.updated_at,
        },
    )?;
    Ok(())
}

pub fn list_league_scores_for_user(
    pool: &Pool,
    season_id: i64,
    user_id: i64,
) -> Result<Vec<LeagueScoreRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT season_id, user_id, music_master_id, score, league_class, party_json, updated_at
         FROM league_scores WHERE season_id = :season_id AND user_id = :user_id ORDER BY music_master_id ASC",
        params! { "season_id" => season_id, "user_id" => user_id },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(LeagueScoreRecord {
                season_id: col(&mut r, 0)?,
                user_id: col(&mut r, 1)?,
                music_master_id: col(&mut r, 2)?,
                score: col(&mut r, 3)?,
                league_class: col(&mut r, 4)?,
                party_json: col(&mut r, 5)?,
                updated_at: col(&mut r, 6)?,
            })
        })
        .collect()
}

pub fn list_league_leaderboard(
    pool: &Pool,
    season_id: i64,
    limit: usize,
) -> Result<Vec<(i64, i64)>> {
    let mut conn = pool.get_conn()?;
    Ok(conn.exec(
        "SELECT user_id, CAST(SUM(score) AS SIGNED) AS total_score
         FROM league_scores WHERE season_id = :season_id
         GROUP BY user_id ORDER BY total_score DESC LIMIT :limit",
        params! { "season_id" => season_id, "limit" => limit as u64 },
    )?)
}

// ---- Audition Clear Parties ----

pub fn upsert_audition_clear_party(
    pool: &Pool,
    audition_master_id: i64,
    user_id: i64,
    score: i64,
    party_json: &str,
    now: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO audition_clear_parties (
            audition_master_id, user_id, score, party_json, created_at, updated_at
         ) VALUES (
            :audition_master_id, :user_id, :score, :party_json, :now, :now
         )
         ON DUPLICATE KEY UPDATE
            party_json = IF(VALUES(score) >= score, VALUES(party_json), party_json),
            score = GREATEST(score, VALUES(score)),
            updated_at = VALUES(updated_at)",
        params! {
            "audition_master_id" => audition_master_id,
            "user_id" => user_id,
            "score" => score,
            "party_json" => party_json,
            "now" => now,
        },
    )?;
    Ok(())
}

pub fn list_audition_clear_parties(
    pool: &Pool,
    audition_master_id: i64,
    limit: usize,
) -> Result<Vec<AuditionClearPartyRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT id, audition_master_id, user_id, score, party_json, created_at, updated_at
         FROM audition_clear_parties
         WHERE audition_master_id = :audition_master_id
         ORDER BY score DESC, updated_at ASC LIMIT :limit",
        params! { "audition_master_id" => audition_master_id, "limit" => limit as u64 },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(AuditionClearPartyRecord {
                id: col(&mut r, 0)?,
                audition_master_id: col(&mut r, 1)?,
                user_id: col(&mut r, 2)?,
                score: col(&mut r, 3)?,
                party_json: col(&mut r, 4)?,
                created_at: col(&mut r, 5)?,
                updated_at: col(&mut r, 6)?,
            })
        })
        .collect()
}

// ---- Masterdata Patches ----

pub fn upsert_masterdata_patch(
    pool: &Pool,
    table_name: &str,
    row_id: i64,
    patch_json: &str,
    now: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO masterdata_patches (table_name, row_id, patch_json, updated_at)
         VALUES (:table_name, :row_id, :patch_json, :now)
         ON DUPLICATE KEY UPDATE
            patch_json = VALUES(patch_json),
            updated_at = VALUES(updated_at)",
        params! {
            "table_name" => table_name,
            "row_id" => row_id,
            "patch_json" => patch_json,
            "now" => now,
        },
    )?;
    Ok(())
}

pub fn list_masterdata_patches(
    pool: &Pool,
    table_name: Option<&str>,
) -> Result<Vec<MasterdataPatchRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = if let Some(tbl) = table_name {
        conn.exec(
            "SELECT table_name, row_id, patch_json, updated_at
             FROM masterdata_patches WHERE table_name = :tbl ORDER BY row_id ASC",
            params! { "tbl" => tbl },
        )?
    } else {
        conn.query(
            "SELECT table_name, row_id, patch_json, updated_at
             FROM masterdata_patches ORDER BY table_name ASC, row_id ASC",
        )?
    };
    rows.into_iter()
        .map(|mut r| {
            Ok(MasterdataPatchRecord {
                table_name: col(&mut r, 0)?,
                row_id: col(&mut r, 1)?,
                patch_json: col(&mut r, 2)?,
                updated_at: col(&mut r, 3)?,
            })
        })
        .collect()
}

pub fn delete_masterdata_patch(pool: &Pool, table_name: &str, row_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM masterdata_patches WHERE table_name = :table_name AND row_id = :row_id",
        params! { "table_name" => table_name, "row_id" => row_id },
    )?;
    Ok(conn.affected_rows() > 0)
}

// ---- Circle Chats, Read State, Logs, Invites & Requests ----

pub fn add_circle_chat(
    pool: &Pool,
    circle_id: &str,
    user_id: i64,
    chat_type: i64,
    message: &str,
    stamp_master_id: i64,
    now: i64,
) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO circle_chats (circle_id, user_id, chat_type, message, stamp_master_id, created_at)
         VALUES (:circle_id, :user_id, :chat_type, :message, :stamp_master_id, :now)",
        params! {
            "circle_id" => circle_id,
            "user_id" => user_id,
            "chat_type" => chat_type,
            "message" => message,
            "stamp_master_id" => stamp_master_id,
            "now" => now,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn list_circle_chats(
    pool: &Pool,
    circle_id: &str,
    limit: usize,
) -> Result<Vec<CircleChatRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT chat_id, circle_id, user_id, chat_type, message, stamp_master_id, created_at
         FROM circle_chats WHERE circle_id = :circle_id ORDER BY chat_id DESC LIMIT :limit",
        params! { "circle_id" => circle_id, "limit" => limit as u64 },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(CircleChatRecord {
                chat_id: col(&mut r, 0)?,
                circle_id: col(&mut r, 1)?,
                user_id: col(&mut r, 2)?,
                chat_type: col(&mut r, 3)?,
                message: col(&mut r, 4)?,
                stamp_master_id: col(&mut r, 5)?,
                created_at: col(&mut r, 6)?,
            })
        })
        .collect()
}

pub fn delete_circle_chat(pool: &Pool, circle_id: &str, chat_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM circle_chats WHERE circle_id = :circle_id AND chat_id = :chat_id",
        params! { "circle_id" => circle_id, "chat_id" => chat_id },
    )?;
    Ok(conn.affected_rows() > 0)
}

pub fn upsert_circle_read_state(
    pool: &Pool,
    circle_id: &str,
    user_id: i64,
    last_read_chat_id: i64,
    now: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO circle_read_state (circle_id, user_id, last_read_chat_id, updated_at)
         VALUES (:circle_id, :user_id, :last_read_chat_id, :now)
         ON DUPLICATE KEY UPDATE
            last_read_chat_id = GREATEST(last_read_chat_id, VALUES(last_read_chat_id)),
            updated_at = VALUES(updated_at)",
        params! {
            "circle_id" => circle_id,
            "user_id" => user_id,
            "last_read_chat_id" => last_read_chat_id,
            "now" => now,
        },
    )?;
    Ok(())
}

pub fn list_circle_read_states(
    pool: &Pool,
    circle_id: &str,
) -> Result<Vec<CircleReadStateRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT circle_id, user_id, last_read_chat_id, updated_at
         FROM circle_read_state WHERE circle_id = :circle_id",
        params! { "circle_id" => circle_id },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(CircleReadStateRecord {
                circle_id: col(&mut r, 0)?,
                user_id: col(&mut r, 1)?,
                last_read_chat_id: col(&mut r, 2)?,
                updated_at: col(&mut r, 3)?,
            })
        })
        .collect()
}

pub fn add_circle_activity_log(
    pool: &Pool,
    circle_id: &str,
    user_id: i64,
    activity_type: i64,
    payload_json: &str,
    now: i64,
) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO circle_activity_logs (circle_id, user_id, activity_type, payload_json, created_at)
         VALUES (:circle_id, :user_id, :activity_type, :payload_json, :now)",
        params! {
            "circle_id" => circle_id,
            "user_id" => user_id,
            "activity_type" => activity_type,
            "payload_json" => payload_json,
            "now" => now,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn list_circle_activity_logs(
    pool: &Pool,
    circle_id: &str,
    limit: usize,
) -> Result<Vec<CircleActivityLogRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT log_id, circle_id, user_id, activity_type, payload_json, created_at
         FROM circle_activity_logs WHERE circle_id = :circle_id ORDER BY log_id DESC LIMIT :limit",
        params! { "circle_id" => circle_id, "limit" => limit as u64 },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(CircleActivityLogRecord {
                log_id: col(&mut r, 0)?,
                circle_id: col(&mut r, 1)?,
                user_id: col(&mut r, 2)?,
                activity_type: col(&mut r, 3)?,
                payload_json: col(&mut r, 4)?,
                created_at: col(&mut r, 5)?,
            })
        })
        .collect()
}

pub fn upsert_circle_invite(
    pool: &Pool,
    circle_id: &str,
    target_user_id: i64,
    inviter_user_id: i64,
    now: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO circle_invites (circle_id, target_user_id, inviter_user_id, created_at)
         VALUES (:circle_id, :target_user_id, :inviter_user_id, :now)
         ON DUPLICATE KEY UPDATE
            inviter_user_id = VALUES(inviter_user_id),
            created_at = VALUES(created_at)",
        params! {
            "circle_id" => circle_id,
            "target_user_id" => target_user_id,
            "inviter_user_id" => inviter_user_id,
            "now" => now,
        },
    )?;
    Ok(())
}

pub fn list_circle_invites_for_user(
    pool: &Pool,
    target_user_id: i64,
) -> Result<Vec<CircleInviteRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT circle_id, target_user_id, inviter_user_id, created_at
         FROM circle_invites WHERE target_user_id = :target_user_id ORDER BY created_at DESC",
        params! { "target_user_id" => target_user_id },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(CircleInviteRecord {
                circle_id: col(&mut r, 0)?,
                target_user_id: col(&mut r, 1)?,
                inviter_user_id: col(&mut r, 2)?,
                created_at: col(&mut r, 3)?,
            })
        })
        .collect()
}

pub fn delete_circle_invite(
    pool: &Pool,
    circle_id: &str,
    target_user_id: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM circle_invites WHERE circle_id = :circle_id AND target_user_id = :target_user_id",
        params! { "circle_id" => circle_id, "target_user_id" => target_user_id },
    )?;
    Ok(conn.affected_rows() > 0)
}

pub fn upsert_circle_request(
    pool: &Pool,
    circle_id: &str,
    user_id: i64,
    now: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO circle_requests (circle_id, user_id, created_at)
         VALUES (:circle_id, :user_id, :now)
         ON DUPLICATE KEY UPDATE created_at = VALUES(created_at)",
        params! { "circle_id" => circle_id, "user_id" => user_id, "now" => now },
    )?;
    Ok(())
}

pub fn list_circle_requests(pool: &Pool, circle_id: &str) -> Result<Vec<CircleRequestRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT circle_id, user_id, created_at
         FROM circle_requests WHERE circle_id = :circle_id ORDER BY created_at ASC",
        params! { "circle_id" => circle_id },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(CircleRequestRecord {
                circle_id: col(&mut r, 0)?,
                user_id: col(&mut r, 1)?,
                created_at: col(&mut r, 2)?,
            })
        })
        .collect()
}

pub fn delete_circle_request(pool: &Pool, circle_id: &str, user_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM circle_requests WHERE circle_id = :circle_id AND user_id = :user_id",
        params! { "circle_id" => circle_id, "user_id" => user_id },
    )?;
    Ok(conn.affected_rows() > 0)
}

// ---- Multi Rooms & Members ----

pub fn upsert_multi_room(pool: &Pool, rec: &MultiRoomRecord) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO multi_rooms (
            room_id, key_code, hall_type, live_setting_master_id, host_user_id,
            status, is_public, selected_music_id, data_json, created_at, updated_at
         ) VALUES (
            :room_id, :key_code, :hall_type, :live_setting_master_id, :host_user_id,
            :status, :is_public, :selected_music_id, :data_json, :created_at, :updated_at
         )
         ON DUPLICATE KEY UPDATE
            key_code = VALUES(key_code),
            hall_type = VALUES(hall_type),
            live_setting_master_id = VALUES(live_setting_master_id),
            host_user_id = VALUES(host_user_id),
            status = VALUES(status),
            is_public = VALUES(is_public),
            selected_music_id = VALUES(selected_music_id),
            data_json = VALUES(data_json),
            updated_at = VALUES(updated_at)",
        params! {
            "room_id" => rec.room_id.as_str(),
            "key_code" => rec.key_code.as_str(),
            "hall_type" => rec.hall_type,
            "live_setting_master_id" => rec.live_setting_master_id,
            "host_user_id" => rec.host_user_id,
            "status" => rec.status,
            "is_public" => bool_to_i64(rec.is_public),
            "selected_music_id" => rec.selected_music_id,
            "data_json" => rec.data_json.as_str(),
            "created_at" => rec.created_at,
            "updated_at" => rec.updated_at,
        },
    )?;
    Ok(())
}

pub fn list_multi_rooms(pool: &Pool, only_public: bool) -> Result<Vec<MultiRoomRecord>> {
    let mut conn = pool.get_conn()?;
    let sql = if only_public {
        "SELECT room_id, key_code, hall_type, live_setting_master_id, host_user_id,
                status, is_public, selected_music_id, data_json, created_at, updated_at
         FROM multi_rooms WHERE is_public = 1 ORDER BY updated_at DESC"
    } else {
        "SELECT room_id, key_code, hall_type, live_setting_master_id, host_user_id,
                status, is_public, selected_music_id, data_json, created_at, updated_at
         FROM multi_rooms ORDER BY updated_at DESC"
    };
    let rows: Vec<Row> = conn.query(sql)?;
    rows.into_iter()
        .map(|mut r| {
            Ok(MultiRoomRecord {
                room_id: col(&mut r, 0)?,
                key_code: col(&mut r, 1)?,
                hall_type: col(&mut r, 2)?,
                live_setting_master_id: col(&mut r, 3)?,
                host_user_id: col(&mut r, 4)?,
                status: col(&mut r, 5)?,
                is_public: opt_i64_to_bool(col(&mut r, 6)?),
                selected_music_id: col(&mut r, 7)?,
                data_json: col(&mut r, 8)?,
                created_at: col(&mut r, 9)?,
                updated_at: col(&mut r, 10)?,
            })
        })
        .collect()
}

pub fn delete_multi_room(pool: &Pool, room_id: &str) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "DELETE FROM multi_rooms WHERE room_id = :room_id",
        params! { "room_id" => room_id },
    )?;
    let affected = tx.affected_rows();
    tx.exec_drop(
        "DELETE FROM multi_room_members WHERE room_id = :room_id",
        params! { "room_id" => room_id },
    )?;
    tx.commit()?;
    Ok(affected > 0)
}

pub fn upsert_multi_room_member(pool: &Pool, rec: &MultiRoomMemberRecord) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO multi_room_members (
            room_id, user_id, member_id, is_ready, difficulty, data_json, joined_at
         ) VALUES (
            :room_id, :user_id, :member_id, :is_ready, :difficulty, :data_json, :joined_at
         )
         ON DUPLICATE KEY UPDATE
            member_id = VALUES(member_id),
            is_ready = VALUES(is_ready),
            difficulty = VALUES(difficulty),
            data_json = VALUES(data_json)",
        params! {
            "room_id" => rec.room_id.as_str(),
            "user_id" => rec.user_id,
            "member_id" => rec.member_id,
            "is_ready" => bool_to_i64(rec.is_ready),
            "difficulty" => rec.difficulty,
            "data_json" => rec.data_json.as_str(),
            "joined_at" => rec.joined_at,
        },
    )?;
    Ok(())
}

pub fn list_multi_room_members(
    pool: &Pool,
    room_id: &str,
) -> Result<Vec<MultiRoomMemberRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT room_id, user_id, member_id, is_ready, difficulty, data_json, joined_at
         FROM multi_room_members WHERE room_id = :room_id ORDER BY member_id ASC, joined_at ASC",
        params! { "room_id" => room_id },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(MultiRoomMemberRecord {
                room_id: col(&mut r, 0)?,
                user_id: col(&mut r, 1)?,
                member_id: col(&mut r, 2)?,
                is_ready: opt_i64_to_bool(col(&mut r, 3)?),
                difficulty: col(&mut r, 4)?,
                data_json: col(&mut r, 5)?,
                joined_at: col(&mut r, 6)?,
            })
        })
        .collect()
}

pub fn remove_multi_room_member(pool: &Pool, room_id: &str, user_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM multi_room_members WHERE room_id = :room_id AND user_id = :user_id",
        params! { "room_id" => room_id, "user_id" => user_id },
    )?;
    Ok(conn.affected_rows() > 0)
}

// ---- User Photos & Albums ----

pub fn upsert_user_photo(pool: &Pool, rec: &UserPhotoRecord) -> Result<i64> {
    let mut conn = pool.get_conn()?;
    if rec.photo_id > 0 {
        let exists: Option<i64> = conn.exec_first(
            "SELECT 1 FROM user_photos WHERE photo_id = :photo_id AND user_id = :user_id",
            params! { "photo_id" => rec.photo_id, "user_id" => rec.user_id },
        )?;
        if exists.is_some() {
            conn.exec_drop(
                "UPDATE user_photos SET title = :title, file_path = :file_path, meta_json = :meta_json, updated_at = :updated_at
                 WHERE photo_id = :photo_id AND user_id = :user_id",
                params! {
                    "title" => rec.title.as_str(),
                    "file_path" => rec.file_path.as_str(),
                    "meta_json" => rec.meta_json.as_str(),
                    "updated_at" => rec.updated_at,
                    "photo_id" => rec.photo_id,
                    "user_id" => rec.user_id,
                },
            )?;
            return Ok(rec.photo_id);
        }
    }
    conn.exec_drop(
        "INSERT INTO user_photos (user_id, title, file_path, meta_json, created_at, updated_at)
         VALUES (:user_id, :title, :file_path, :meta_json, :created_at, :updated_at)",
        params! {
            "user_id" => rec.user_id,
            "title" => rec.title.as_str(),
            "file_path" => rec.file_path.as_str(),
            "meta_json" => rec.meta_json.as_str(),
            "created_at" => rec.created_at,
            "updated_at" => rec.updated_at,
        },
    )?;
    Ok(conn.last_insert_id() as i64)
}

pub fn list_user_photos(pool: &Pool, user_id: i64) -> Result<Vec<UserPhotoRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT photo_id, user_id, title, file_path, meta_json, created_at, updated_at
         FROM user_photos WHERE user_id = :user_id ORDER BY photo_id DESC",
        params! { "user_id" => user_id },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(UserPhotoRecord {
                photo_id: col(&mut r, 0)?,
                user_id: col(&mut r, 1)?,
                title: col(&mut r, 2)?,
                file_path: col(&mut r, 3)?,
                meta_json: col(&mut r, 4)?,
                created_at: col(&mut r, 5)?,
                updated_at: col(&mut r, 6)?,
            })
        })
        .collect()
}

pub fn get_user_photo(pool: &Pool, photo_id: i64) -> Result<Option<UserPhotoRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT photo_id, user_id, title, file_path, meta_json, created_at, updated_at
         FROM user_photos WHERE photo_id = :photo_id",
        params! { "photo_id" => photo_id },
    )?;
    row.map(|mut r| {
        Ok(UserPhotoRecord {
            photo_id: col(&mut r, 0)?,
            user_id: col(&mut r, 1)?,
            title: col(&mut r, 2)?,
            file_path: col(&mut r, 3)?,
            meta_json: col(&mut r, 4)?,
            created_at: col(&mut r, 5)?,
            updated_at: col(&mut r, 6)?,
        })
    })
    .transpose()
}

pub fn delete_user_photo(pool: &Pool, user_id: i64, photo_id: i64) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM user_photos WHERE photo_id = :photo_id AND user_id = :user_id",
        params! { "photo_id" => photo_id, "user_id" => user_id },
    )?;
    Ok(conn.affected_rows() > 0)
}

pub fn upsert_user_album(pool: &Pool, rec: &UserAlbumRecord) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO user_albums (user_id, slot_index, photo_id, is_public, data_json, updated_at)
         VALUES (:user_id, :slot_index, :photo_id, :is_public, :data_json, :updated_at)
         ON DUPLICATE KEY UPDATE
            photo_id = VALUES(photo_id),
            is_public = VALUES(is_public),
            data_json = VALUES(data_json),
            updated_at = VALUES(updated_at)",
        params! {
            "user_id" => rec.user_id,
            "slot_index" => rec.slot_index,
            "photo_id" => rec.photo_id,
            "is_public" => bool_to_i64(rec.is_public),
            "data_json" => rec.data_json.as_str(),
            "updated_at" => rec.updated_at,
        },
    )?;
    Ok(())
}

pub fn list_user_albums(pool: &Pool, user_id: i64) -> Result<Vec<UserAlbumRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = conn.exec(
        "SELECT album_id, user_id, slot_index, photo_id, is_public, data_json, updated_at
         FROM user_albums WHERE user_id = :user_id ORDER BY slot_index ASC",
        params! { "user_id" => user_id },
    )?;
    rows.into_iter()
        .map(|mut r| {
            Ok(UserAlbumRecord {
                album_id: col(&mut r, 0)?,
                user_id: col(&mut r, 1)?,
                slot_index: col(&mut r, 2)?,
                photo_id: col(&mut r, 3)?,
                is_public: opt_i64_to_bool(col(&mut r, 4)?),
                data_json: col(&mut r, 5)?,
                updated_at: col(&mut r, 6)?,
            })
        })
        .collect()
}

// ---- Developer Applications & API Keys ----

fn map_developer_application_row(mut r: Row) -> Result<DeveloperApplicationRecord> {
    Ok(DeveloperApplicationRecord {
        id: col(&mut r, 0)?,
        web_user_id: col(&mut r, 1)?,
        app_name: col(&mut r, 2)?,
        description: col(&mut r, 3)?,
        contact: col(&mut r, 4)?,
        requested_scopes: col(&mut r, 5)?,
        status: col(&mut r, 6)?,
        review_note: col(&mut r, 7)?,
        rate_limit_per_min: col(&mut r, 8)?,
        created_at: col(&mut r, 9)?,
        reviewed_at: col(&mut r, 10)?,
    })
}

fn map_developer_api_key_row(mut r: Row) -> Result<DeveloperApiKeyRecord> {
    Ok(DeveloperApiKeyRecord {
        key_id: col(&mut r, 0)?,
        web_user_id: col(&mut r, 1)?,
        app_id: col(&mut r, 2)?,
        name: col(&mut r, 3)?,
        key_prefix: col(&mut r, 4)?,
        key_hash: col(&mut r, 5)?,
        scopes: col(&mut r, 6)?,
        enabled: opt_i64_to_bool(col(&mut r, 7)?),
        rate_limit_per_min: col(&mut r, 8)?,
        request_count: col(&mut r, 9)?,
        last_used_at: col(&mut r, 10)?,
        created_at: col(&mut r, 11)?,
    })
}

pub fn create_developer_application(
    pool: &Pool,
    web_user_id: i64,
    app_name: &str,
    description: &str,
    contact: &str,
    requested_scopes: &str,
    now: i64,
) -> Result<DeveloperApplicationRecord> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO developer_applications (
            web_user_id, app_name, description, contact, requested_scopes,
            status, review_note, rate_limit_per_min, created_at, reviewed_at
         ) VALUES (
            :web_user_id, :app_name, :description, :contact, :requested_scopes,
            'pending', '', 60, :now, 0
         )",
        params! {
            "web_user_id" => web_user_id,
            "app_name" => app_name,
            "description" => description,
            "contact" => contact,
            "requested_scopes" => requested_scopes,
            "now" => now,
        },
    )?;
    let id = conn.last_insert_id() as i64;
    Ok(DeveloperApplicationRecord {
        id,
        web_user_id,
        app_name: app_name.to_string(),
        description: description.to_string(),
        contact: contact.to_string(),
        requested_scopes: requested_scopes.to_string(),
        status: "pending".to_string(),
        review_note: String::new(),
        rate_limit_per_min: 60,
        created_at: now,
        reviewed_at: 0,
    })
}

pub fn list_developer_applications(
    pool: &Pool,
    web_user_id: Option<i64>,
) -> Result<Vec<DeveloperApplicationRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = if let Some(wid) = web_user_id {
        conn.exec(
            "SELECT id, web_user_id, app_name, description, contact, requested_scopes,
                    status, review_note, rate_limit_per_min, created_at, reviewed_at
             FROM developer_applications WHERE web_user_id = :wid ORDER BY id DESC",
            params! { "wid" => wid },
        )?
    } else {
        conn.query(
            "SELECT id, web_user_id, app_name, description, contact, requested_scopes,
                    status, review_note, rate_limit_per_min, created_at, reviewed_at
             FROM developer_applications ORDER BY id DESC",
        )?
    };
    rows.into_iter().map(map_developer_application_row).collect()
}

pub fn get_developer_application(
    pool: &Pool,
    id: i64,
) -> Result<Option<DeveloperApplicationRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT id, web_user_id, app_name, description, contact, requested_scopes,
                status, review_note, rate_limit_per_min, created_at, reviewed_at
         FROM developer_applications WHERE id = :id",
        params! { "id" => id },
    )?;
    row.map(map_developer_application_row).transpose()
}

pub fn review_developer_application(
    pool: &Pool,
    id: i64,
    status: &str,
    review_note: &str,
    scopes: Option<&str>,
    rate_limit_per_min: Option<i64>,
    reviewed_at: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    tx.exec_drop(
        "UPDATE developer_applications
         SET status = :status,
             review_note = :review_note,
             requested_scopes = COALESCE(:scopes, requested_scopes),
             rate_limit_per_min = COALESCE(:rate_limit_per_min, rate_limit_per_min),
             reviewed_at = :reviewed_at
         WHERE id = :id",
        params! {
            "status" => status,
            "review_note" => review_note,
            "scopes" => scopes,
            "rate_limit_per_min" => rate_limit_per_min,
            "reviewed_at" => reviewed_at,
            "id" => id,
        },
    )?;
    let exists = if tx.affected_rows() > 0 {
        true
    } else {
        tx.exec_first::<i64, _, _>(
            "SELECT 1 FROM developer_applications WHERE id = :id",
            params! { "id" => id },
        )?
        .is_some()
    };
    if exists && status == "revoked" {
        tx.exec_drop(
            "UPDATE developer_api_keys SET enabled = 0 WHERE app_id = :app_id",
            params! { "app_id" => id },
        )?;
    }
    tx.commit()?;
    Ok(exists)
}

pub fn create_developer_api_key(
    pool: &Pool,
    web_user_id: i64,
    app_id: i64,
    name: &str,
    key_prefix: &str,
    key_hash: &str,
    scopes: &str,
    rate_limit_per_min: i64,
    now: i64,
) -> Result<DeveloperApiKeyRecord> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO developer_api_keys (
            web_user_id, app_id, name, key_prefix, key_hash, scopes,
            enabled, rate_limit_per_min, request_count, last_used_at, created_at
         ) VALUES (
            :web_user_id, :app_id, :name, :key_prefix, :key_hash, :scopes,
            1, :rate_limit_per_min, 0, 0, :now
         )",
        params! {
            "web_user_id" => web_user_id,
            "app_id" => app_id,
            "name" => name,
            "key_prefix" => key_prefix,
            "key_hash" => key_hash,
            "scopes" => scopes,
            "rate_limit_per_min" => rate_limit_per_min,
            "now" => now,
        },
    )?;
    let key_id = conn.last_insert_id() as i64;
    Ok(DeveloperApiKeyRecord {
        key_id,
        web_user_id,
        app_id,
        name: name.to_string(),
        key_prefix: key_prefix.to_string(),
        key_hash: key_hash.to_string(),
        scopes: scopes.to_string(),
        enabled: true,
        rate_limit_per_min,
        request_count: 0,
        last_used_at: 0,
        created_at: now,
    })
}

pub fn list_developer_api_keys(
    pool: &Pool,
    web_user_id: Option<i64>,
) -> Result<Vec<DeveloperApiKeyRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<Row> = if let Some(wid) = web_user_id {
        conn.exec(
            "SELECT key_id, web_user_id, app_id, name, key_prefix, key_hash, scopes,
                    enabled, rate_limit_per_min, request_count, last_used_at, created_at
             FROM developer_api_keys WHERE web_user_id = :wid ORDER BY key_id DESC",
            params! { "wid" => wid },
        )?
    } else {
        conn.query(
            "SELECT key_id, web_user_id, app_id, name, key_prefix, key_hash, scopes,
                    enabled, rate_limit_per_min, request_count, last_used_at, created_at
             FROM developer_api_keys ORDER BY key_id DESC",
        )?
    };
    rows.into_iter().map(map_developer_api_key_row).collect()
}

pub fn find_developer_api_key_by_hash(
    pool: &Pool,
    key_hash: &str,
) -> Result<Option<DeveloperApiKeyRecord>> {
    let mut conn = pool.get_conn()?;
    let row: Option<Row> = conn.exec_first(
        "SELECT key_id, web_user_id, app_id, name, key_prefix, key_hash, scopes,
                enabled, rate_limit_per_min, request_count, last_used_at, created_at
         FROM developer_api_keys WHERE key_hash = :key_hash",
        params! { "key_hash" => key_hash },
    )?;
    row.map(map_developer_api_key_row).transpose()
}

pub fn touch_developer_api_key_usage(pool: &Pool, key_id: i64, now: i64) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "UPDATE developer_api_keys
         SET request_count = request_count + 1, last_used_at = :now
         WHERE key_id = :key_id",
        params! { "now" => now, "key_id" => key_id },
    )?;
    Ok(())
}

pub fn revoke_developer_api_key(
    pool: &Pool,
    key_id: i64,
    web_user_id_filter: Option<i64>,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    if let Some(wid) = web_user_id_filter {
        conn.exec_drop(
            "UPDATE developer_api_keys SET enabled = 0 WHERE key_id = :key_id AND web_user_id = :wid",
            params! { "key_id" => key_id, "wid" => wid },
        )?;
        if conn.affected_rows() > 0 {
            return Ok(true);
        }
        let exists: Option<i64> = conn.exec_first(
            "SELECT 1 FROM developer_api_keys WHERE key_id = :key_id AND web_user_id = :wid",
            params! { "key_id" => key_id, "wid" => wid },
        )?;
        Ok(exists.is_some())
    } else {
        conn.exec_drop(
            "UPDATE developer_api_keys SET enabled = 0 WHERE key_id = :key_id",
            params! { "key_id" => key_id },
        )?;
        if conn.affected_rows() > 0 {
            return Ok(true);
        }
        let exists: Option<i64> = conn.exec_first(
            "SELECT 1 FROM developer_api_keys WHERE key_id = :key_id",
            params! { "key_id" => key_id },
        )?;
        Ok(exists.is_some())
    }
}

// ---- Targeted Per-Account Custom Chart Pushes ----

pub fn push_custom_chart_to_user(
    pool: &Pool,
    game_user_id: i64,
    chart_id: i64,
    web_user_id: i64,
    pushed_at: i64,
) -> Result<()> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO user_custom_chart_pushes (game_user_id, chart_id, pushed_by_web_user_id, pushed_at)
         VALUES (:game_user_id, :chart_id, :web_user_id, :pushed_at)
         ON DUPLICATE KEY UPDATE
            pushed_by_web_user_id = VALUES(pushed_by_web_user_id),
            pushed_at = VALUES(pushed_at)",
        params! {
            "game_user_id" => game_user_id,
            "chart_id" => chart_id,
            "web_user_id" => web_user_id,
            "pushed_at" => pushed_at,
        },
    )?;
    Ok(())
}

pub fn unpush_custom_chart_from_user(
    pool: &Pool,
    game_user_id: i64,
    chart_id: i64,
) -> Result<bool> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "DELETE FROM user_custom_chart_pushes WHERE game_user_id = :game_user_id AND chart_id = :chart_id",
        params! { "game_user_id" => game_user_id, "chart_id" => chart_id },
    )?;
    Ok(conn.affected_rows() > 0)
}

pub fn list_pushed_charts_for_user(
    pool: &Pool,
    game_user_id: i64,
) -> Result<Vec<UserCustomChartPushRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<(i64, i64, i64, i64)> = conn.exec(
        "SELECT game_user_id, chart_id, pushed_by_web_user_id, pushed_at
         FROM user_custom_chart_pushes
         WHERE game_user_id = :game_user_id
         ORDER BY pushed_at DESC",
        params! { "game_user_id" => game_user_id },
    )?;
    Ok(rows
        .into_iter()
        .map(
            |(game_user_id, chart_id, pushed_by_web_user_id, pushed_at)| {
                UserCustomChartPushRecord {
                    game_user_id,
                    chart_id,
                    pushed_by_web_user_id,
                    pushed_at,
                }
            },
        )
        .collect())
}

pub fn list_pushed_charts_for_web_user(
    pool: &Pool,
    web_user_id: i64,
) -> Result<Vec<UserCustomChartPushRecord>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<(i64, i64, i64, i64)> = conn.exec(
        "SELECT game_user_id, chart_id, pushed_by_web_user_id, pushed_at
         FROM user_custom_chart_pushes
         WHERE pushed_by_web_user_id = :web_user_id
         ORDER BY pushed_at DESC",
        params! { "web_user_id" => web_user_id },
    )?;
    Ok(rows
        .into_iter()
        .map(
            |(game_user_id, chart_id, pushed_by_web_user_id, pushed_at)| {
                UserCustomChartPushRecord {
                    game_user_id,
                    chart_id,
                    pushed_by_web_user_id,
                    pushed_at,
                }
            },
        )
        .collect())
}
