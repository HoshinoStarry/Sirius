use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
enum DbBackend {
    Sqlite(Arc<Mutex<Connection>>),
    #[cfg(feature = "mysql-backend")]
    Mysql(mysql::Pool),
}

#[derive(Clone)]
pub struct Db {
    backend: DbBackend,
}

macro_rules! dispatch_mysql {
    ($self:expr, $func:ident $(, $arg:expr)*) => {
        #[cfg(feature = "mysql-backend")]
        if let DbBackend::Mysql(ref pool) = $self.backend {
            return crate::db_mysql::$func(pool $(, $arg)*);
        }
    };
}

const MYSQL_SCHEMA_DDL: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS kv_state (
        k VARCHAR(255) PRIMARY KEY,
        v LONGTEXT NOT NULL
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS accounts (
        user_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        credential VARCHAR(255) NOT NULL UNIQUE,
        api_token VARCHAR(512) NULL,
        platform VARCHAR(64) NOT NULL DEFAULT 'Android',
        ban_level BIGINT NOT NULL DEFAULT 0,
        warned_until BIGINT NULL,
        registered_at BIGINT NOT NULL DEFAULT 0,
        last_login_at BIGINT NOT NULL DEFAULT 0
    ) ENGINE=InnoDB AUTO_INCREMENT=100001 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS hash_user_id (
        hash_user_id VARCHAR(255) PRIMARY KEY,
        user_id BIGINT NOT NULL UNIQUE
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS user_objects (
        user_id BIGINT NOT NULL,
        type_name VARCHAR(255) NOT NULL,
        row_id BIGINT NOT NULL,
        data_json LONGTEXT NOT NULL,
        PRIMARY KEY (user_id, type_name, row_id),
        INDEX idx_user_objects_lookup (user_id, type_name)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS user_kv (
        user_id BIGINT NOT NULL,
        k VARCHAR(255) NOT NULL,
        v LONGTEXT NOT NULL,
        PRIMARY KEY (user_id, k)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS friends (
        user_id BIGINT NOT NULL,
        target_user_id BIGINT NOT NULL,
        status BIGINT NOT NULL DEFAULT 0,
        created_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (user_id, target_user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS circles (
        circle_id VARCHAR(255) PRIMARY KEY,
        data_json LONGTEXT NOT NULL
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS circle_members (
        circle_id VARCHAR(255) NOT NULL,
        user_id BIGINT NOT NULL,
        role BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (circle_id, user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS asset_zip_index (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        source_id VARCHAR(255) NOT NULL,
        source_kind VARCHAR(64) NOT NULL,
        category VARCHAR(64) NOT NULL,
        platform VARCHAR(64) NOT NULL,
        rel_path VARCHAR(512) NOT NULL,
        zip_location TEXT NOT NULL,
        zip_name VARCHAR(255) NOT NULL,
        lh_offset BIGINT NOT NULL,
        comp_size BIGINT NOT NULL,
        uncomp_size BIGINT NOT NULL,
        method BIGINT NOT NULL,
        crc32 BIGINT NOT NULL,
        INDEX idx_asset_lookup (category, platform, rel_path),
        INDEX idx_asset_source (source_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS asset_cache_lru (
        cache_key VARCHAR(255) PRIMARY KEY,
        file_path TEXT NOT NULL,
        size_bytes BIGINT NOT NULL,
        last_accessed BIGINT NOT NULL
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS custom_charts (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        music_id BIGINT NOT NULL,
        difficulty BIGINT NOT NULL,
        filename VARCHAR(255) NOT NULL,
        title VARCHAR(255) NOT NULL,
        composer VARCHAR(255) NOT NULL DEFAULT '',
        lyric_writer VARCHAR(255) NOT NULL DEFAULT '',
        arranger VARCHAR(255) NOT NULL DEFAULT '',
        level BIGINT NOT NULL DEFAULT 25,
        note_count BIGINT NOT NULL DEFAULT 0,
        enabled BIGINT NOT NULL DEFAULT 1,
        file_path TEXT NOT NULL,
        music_override_json LONGTEXT NOT NULL,
        live_override_json LONGTEXT NOT NULL,
        author_web_user_id BIGINT NULL,
        author_name VARCHAR(255) NOT NULL DEFAULT '',
        approval_status VARCHAR(64) NOT NULL DEFAULT 'approved',
        audio_source_path VARCHAR(512) NOT NULL DEFAULT '',
        audio_acb_path VARCHAR(512) NOT NULL DEFAULT '',
        audio_awb_path VARCHAR(512) NOT NULL DEFAULT '',
        audio_status VARCHAR(32) NOT NULL DEFAULT 'none',
        audio_error LONGTEXT NOT NULL,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0,
        UNIQUE KEY uq_custom_charts_music_file (music_id, filename),
        INDEX idx_custom_charts_lookup (music_id, filename, enabled)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS custom_events (
        event_id BIGINT PRIMARY KEY,
        name VARCHAR(255) NOT NULL,
        description TEXT NOT NULL,
        event_type BIGINT NOT NULL DEFAULT 20,
        start_date VARCHAR(128) NOT NULL,
        end_date VARCHAR(128) NOT NULL,
        enabled BIGINT NOT NULL DEFAULT 1,
        bonus_attribute BIGINT NOT NULL DEFAULT 0,
        point_multiplier DOUBLE NOT NULL DEFAULT 1.0,
        featured_music_ids_json LONGTEXT NOT NULL,
        point_rewards_json LONGTEXT NOT NULL,
        ranking_rewards_json LONGTEXT NOT NULL,
        master_override_json LONGTEXT NOT NULL,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS custom_event_progress (
        event_id BIGINT NOT NULL,
        user_id BIGINT NOT NULL,
        points BIGINT NOT NULL DEFAULT 0,
        claimed_tiers_json LONGTEXT NOT NULL,
        updated_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (event_id, user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS web_users (
        web_user_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        username VARCHAR(255) NOT NULL UNIQUE,
        display_name VARCHAR(255) NOT NULL DEFAULT '',
        password_hash VARCHAR(512) NOT NULL,
        disabled BIGINT NOT NULL DEFAULT 0,
        active_game_user_id BIGINT NULL,
        role VARCHAR(32) NOT NULL DEFAULT 'player',
        email VARCHAR(255) NOT NULL DEFAULT '',
        canonical_email VARCHAR(255) NOT NULL DEFAULT '',
        email_verified_at BIGINT NOT NULL DEFAULT 0,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_web_users_canonical_email (canonical_email)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS email_verification_codes (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        purpose VARCHAR(32) NOT NULL,
        email VARCHAR(255) NOT NULL,
        canonical_email VARCHAR(255) NOT NULL,
        code_hash VARCHAR(128) NOT NULL,
        client_ip VARCHAR(64) NOT NULL DEFAULT '',
        attempts BIGINT NOT NULL DEFAULT 0,
        consumed BIGINT NOT NULL DEFAULT 0,
        created_at BIGINT NOT NULL,
        expires_at BIGINT NOT NULL,
        INDEX idx_email_codes_lookup (canonical_email, purpose, consumed, created_at),
        INDEX idx_email_codes_ip (client_ip, created_at)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS web_passkeys (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        web_user_id BIGINT NOT NULL,
        credential_id VARCHAR(512) NOT NULL UNIQUE,
        public_key_cose TEXT NOT NULL,
        alg INT NOT NULL,
        sign_count BIGINT NOT NULL DEFAULT 0,
        label VARCHAR(128) NOT NULL DEFAULT '',
        transports VARCHAR(255) NOT NULL DEFAULT '',
        created_at BIGINT NOT NULL,
        last_used_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_web_passkeys_user (web_user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS web_user_game_bindings (
        web_user_id BIGINT NOT NULL UNIQUE,
        game_user_id BIGINT NOT NULL UNIQUE,
        bound_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (web_user_id, game_user_id),
        INDEX idx_web_bindings_user (web_user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS announcements (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        title VARCHAR(255) NOT NULL,
        body LONGTEXT NOT NULL,
        banner_path VARCHAR(512) NOT NULL DEFAULT '',
        notification_tab_category BIGINT NOT NULL DEFAULT 1,
        notification_category BIGINT NOT NULL DEFAULT 1,
        is_confirmation BIGINT NOT NULL DEFAULT 0,
        sort_order BIGINT NOT NULL DEFAULT 0,
        enabled BIGINT NOT NULL DEFAULT 1,
        posting_at VARCHAR(128) NOT NULL,
        last_updated_at VARCHAR(128) NOT NULL,
        start_at VARCHAR(128) NOT NULL DEFAULT '',
        end_at VARCHAR(128) NOT NULL DEFAULT '',
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS login_bonuses (
        login_bonus_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        title VARCHAR(255) NOT NULL,
        bonus_type BIGINT NOT NULL DEFAULT 1,
        layout_type BIGINT NOT NULL DEFAULT 1,
        start_date VARCHAR(128) NOT NULL,
        end_date VARCHAR(128) NOT NULL DEFAULT '',
        message_template TEXT NOT NULL,
        background_image_path VARCHAR(512) NOT NULL DEFAULT '',
        cardboard_image_path VARCHAR(512) NOT NULL DEFAULT '',
        logo_image_path VARCHAR(512) NOT NULL DEFAULT '',
        total_days BIGINT NOT NULL DEFAULT 7,
        is_loop BIGINT NOT NULL DEFAULT 1,
        sort_order BIGINT NOT NULL DEFAULT 0,
        details_json LONGTEXT NOT NULL,
        navigation_spine_id VARCHAR(255) NOT NULL DEFAULT '',
        voice_asset_id VARCHAR(255) NOT NULL DEFAULT '',
        send_to_inbox BIGINT NOT NULL DEFAULT 0,
        enabled BIGINT NOT NULL DEFAULT 1,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS user_login_bonus_progress (
        user_id BIGINT NOT NULL,
        login_bonus_id BIGINT NOT NULL,
        current_login_count BIGINT NOT NULL DEFAULT 0,
        last_claimed_reset_micros BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (user_id, login_bonus_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS cdkeys (
        code VARCHAR(255) PRIMARY KEY,
        title VARCHAR(255) NOT NULL DEFAULT '',
        description TEXT NOT NULL,
        rewards_json LONGTEXT NOT NULL,
        max_uses BIGINT NOT NULL DEFAULT 1,
        used_count BIGINT NOT NULL DEFAULT 0,
        per_user_limit BIGINT NOT NULL DEFAULT 1,
        expires_at BIGINT NOT NULL DEFAULT 0,
        enabled BIGINT NOT NULL DEFAULT 1,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS cdkey_redemptions (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        code VARCHAR(255) NOT NULL,
        user_id BIGINT NOT NULL,
        redeemed_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_cdkey_redemptions_lookup (code, user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS web_shop_offers (
        offer_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        title VARCHAR(255) NOT NULL,
        description TEXT NOT NULL,
        category VARCHAR(128) NOT NULL DEFAULT 'general',
        price_label VARCHAR(128) NOT NULL DEFAULT 'Free',
        jewel_shop_item_master_id BIGINT NOT NULL DEFAULT 0,
        rewards_json LONGTEXT NOT NULL,
        max_claims_per_user BIGINT NOT NULL DEFAULT 1,
        enabled BIGINT NOT NULL DEFAULT 1,
        sort_order BIGINT NOT NULL DEFAULT 0,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS web_shop_claims (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        offer_id BIGINT NOT NULL,
        user_id BIGINT NOT NULL,
        web_user_id BIGINT NULL,
        claimed_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_web_shop_claims_lookup (offer_id, user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS gacha_histories (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        user_id BIGINT NOT NULL,
        gacha_master_id BIGINT NOT NULL,
        draw_count BIGINT NOT NULL DEFAULT 1,
        results_json LONGTEXT NOT NULL,
        created_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_gacha_histories_user (user_id, created_at DESC)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS gacha_user_state (
        user_id BIGINT NOT NULL,
        gacha_master_id BIGINT NOT NULL,
        total_draws BIGINT NOT NULL DEFAULT 0,
        pity_count BIGINT NOT NULL DEFAULT 0,
        exchange_points BIGINT NOT NULL DEFAULT 0,
        daily_free_used_at BIGINT NOT NULL DEFAULT 0,
        reroll_results_json LONGTEXT NOT NULL,
        selected_things_json LONGTEXT NOT NULL,
        updated_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (user_id, gacha_master_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS league_seasons (
        season_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        title VARCHAR(255) NOT NULL,
        start_date VARCHAR(128) NOT NULL,
        end_date VARCHAR(128) NOT NULL,
        featured_music_ids_json LONGTEXT NOT NULL,
        enabled BIGINT NOT NULL DEFAULT 1,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS league_scores (
        season_id BIGINT NOT NULL,
        user_id BIGINT NOT NULL,
        music_master_id BIGINT NOT NULL DEFAULT 0,
        score BIGINT NOT NULL DEFAULT 0,
        league_class BIGINT NOT NULL DEFAULT 1,
        party_json LONGTEXT NOT NULL,
        updated_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (season_id, user_id, music_master_id),
        INDEX idx_league_scores_rank (season_id, score DESC)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS audition_clear_parties (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        audition_master_id BIGINT NOT NULL,
        user_id BIGINT NOT NULL,
        score BIGINT NOT NULL DEFAULT 0,
        party_json LONGTEXT NOT NULL,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0,
        UNIQUE KEY uq_audition_parties (audition_master_id, user_id),
        INDEX idx_audition_parties_lookup (audition_master_id, score DESC)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS masterdata_patches (
        table_name VARCHAR(255) NOT NULL,
        row_id BIGINT NOT NULL,
        patch_json LONGTEXT NOT NULL,
        updated_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (table_name, row_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS circle_chats (
        chat_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        circle_id VARCHAR(255) NOT NULL,
        user_id BIGINT NOT NULL,
        chat_type BIGINT NOT NULL DEFAULT 1,
        message TEXT NOT NULL,
        stamp_master_id BIGINT NOT NULL DEFAULT 0,
        created_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_circle_chats_lookup (circle_id, chat_id DESC)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS circle_read_state (
        circle_id VARCHAR(255) NOT NULL,
        user_id BIGINT NOT NULL,
        last_read_chat_id BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (circle_id, user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS circle_activity_logs (
        log_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        circle_id VARCHAR(255) NOT NULL,
        user_id BIGINT NOT NULL,
        activity_type BIGINT NOT NULL DEFAULT 0,
        payload_json LONGTEXT NOT NULL,
        created_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_circle_activity_lookup (circle_id, log_id DESC)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS circle_invites (
        circle_id VARCHAR(255) NOT NULL,
        target_user_id BIGINT NOT NULL,
        inviter_user_id BIGINT NOT NULL,
        created_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (circle_id, target_user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS circle_requests (
        circle_id VARCHAR(255) NOT NULL,
        user_id BIGINT NOT NULL,
        created_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (circle_id, user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS multi_rooms (
        room_id VARCHAR(255) PRIMARY KEY,
        key_code VARCHAR(64) NOT NULL DEFAULT '',
        hall_type BIGINT NOT NULL DEFAULT 0,
        live_setting_master_id BIGINT NOT NULL DEFAULT 0,
        host_user_id BIGINT NOT NULL,
        status BIGINT NOT NULL DEFAULT 0,
        is_public BIGINT NOT NULL DEFAULT 0,
        selected_music_id BIGINT NOT NULL DEFAULT 0,
        data_json LONGTEXT NOT NULL,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS multi_room_members (
        room_id VARCHAR(255) NOT NULL,
        user_id BIGINT NOT NULL,
        member_id BIGINT NOT NULL DEFAULT 0,
        is_ready BIGINT NOT NULL DEFAULT 0,
        difficulty BIGINT NOT NULL DEFAULT 0,
        data_json LONGTEXT NOT NULL,
        joined_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (room_id, user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS user_photos (
        photo_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        user_id BIGINT NOT NULL,
        title VARCHAR(255) NOT NULL DEFAULT '',
        file_path TEXT NOT NULL,
        meta_json LONGTEXT NOT NULL,
        created_at BIGINT NOT NULL DEFAULT 0,
        updated_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_user_photos_user (user_id, photo_id DESC)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS user_albums (
        album_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        user_id BIGINT NOT NULL,
        slot_index BIGINT NOT NULL DEFAULT 0,
        photo_id BIGINT NULL,
        is_public BIGINT NOT NULL DEFAULT 1,
        data_json LONGTEXT NOT NULL,
        updated_at BIGINT NOT NULL DEFAULT 0,
        UNIQUE KEY uq_user_albums_slot (user_id, slot_index)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS developer_applications (
        id BIGINT AUTO_INCREMENT PRIMARY KEY,
        web_user_id BIGINT NOT NULL,
        app_name VARCHAR(255) NOT NULL,
        description LONGTEXT NOT NULL,
        contact VARCHAR(255) NOT NULL DEFAULT '',
        requested_scopes VARCHAR(255) NOT NULL DEFAULT 'profile,scores,box',
        status VARCHAR(32) NOT NULL DEFAULT 'pending',
        review_note LONGTEXT NOT NULL,
        rate_limit_per_min INT NOT NULL DEFAULT 60,
        created_at BIGINT NOT NULL DEFAULT 0,
        reviewed_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_dev_apps_user (web_user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS developer_api_keys (
        key_id BIGINT AUTO_INCREMENT PRIMARY KEY,
        web_user_id BIGINT NOT NULL,
        app_id BIGINT NOT NULL,
        name VARCHAR(255) NOT NULL DEFAULT 'Default Key',
        key_prefix VARCHAR(32) NOT NULL,
        key_hash VARCHAR(128) NOT NULL UNIQUE,
        scopes VARCHAR(255) NOT NULL DEFAULT 'profile,scores,box',
        enabled TINYINT(1) NOT NULL DEFAULT 1,
        rate_limit_per_min INT NOT NULL DEFAULT 60,
        request_count BIGINT NOT NULL DEFAULT 0,
        last_used_at BIGINT NOT NULL DEFAULT 0,
        created_at BIGINT NOT NULL DEFAULT 0,
        INDEX idx_dev_keys_user (web_user_id),
        INDEX idx_dev_keys_app (app_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
    "CREATE TABLE IF NOT EXISTS user_custom_chart_pushes (
        game_user_id BIGINT NOT NULL,
        chart_id BIGINT NOT NULL,
        pushed_by_web_user_id BIGINT NOT NULL DEFAULT 0,
        pushed_at BIGINT NOT NULL DEFAULT 0,
        PRIMARY KEY (game_user_id, chart_id),
        INDEX idx_user_chart_pushes_web (pushed_by_web_user_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci",
];

pub fn mysql_schema_ddl() -> &'static [&'static str] {
    MYSQL_SCHEMA_DDL
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountRow {
    pub user_id: i64,
    pub credential: String,
    pub api_token: Option<String>,
    pub platform: String,
    pub ban_level: i64,
    pub warned_until: Option<i64>,
    pub registered_at: i64,
    pub last_login_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetZipEntryRecord {
    pub id: Option<i64>,
    pub source_id: String,
    pub source_kind: String, // "local" | "remote"
    pub category: String,    // "2d-assets" | "3d-assets" | "cri-assets" | "Notations" | "static-assets" | "scenes" | "masterdata"
    pub platform: String,    // "android" | "ios" | "shared"
    pub rel_path: String,
    pub zip_location: String, // file path or canonical URL
    pub zip_name: String,
    pub lh_offset: u64,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub method: u16,
    pub crc32: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomChartRecord {
    pub id: i64,
    pub music_id: i64,
    pub difficulty: i64,
    pub filename: String,
    pub title: String,
    pub composer: String,
    pub lyric_writer: String,
    pub arranger: String,
    pub level: i64,
    pub note_count: i64,
    pub enabled: bool,
    pub file_path: String,
    pub music_override_json: String,
    pub live_override_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomEventRecord {
    pub event_id: i64,
    pub name: String,
    pub description: String,
    pub event_type: i64,
    pub start_date: String,
    pub end_date: String,
    pub enabled: bool,
    pub bonus_attribute: i64,
    pub point_multiplier: f64,
    pub featured_music_ids_json: String,
    pub point_rewards_json: String,
    pub ranking_rewards_json: String,
    pub master_override_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomEventProgressRecord {
    pub event_id: i64,
    pub user_id: i64,
    pub points: i64,
    pub claimed_tiers_json: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomChartDetailRecord {
    pub id: i64,
    pub music_id: i64,
    pub difficulty: i64,
    pub filename: String,
    pub title: String,
    pub composer: String,
    pub lyric_writer: String,
    pub arranger: String,
    pub level: i64,
    pub note_count: i64,
    pub enabled: bool,
    pub file_path: String,
    pub music_override_json: String,
    pub live_override_json: String,
    pub author_web_user_id: Option<i64>,
    pub author_name: String,
    pub approval_status: String,
    pub audio_source_path: String,
    pub audio_acb_path: String,
    pub audio_awb_path: String,
    pub audio_status: String,
    pub audio_error: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebUserRow {
    pub web_user_id: i64,
    pub username: String,
    pub display_name: String,
    pub password_hash: String,
    pub disabled: bool,
    pub active_game_user_id: Option<i64>,
    pub role: String,
    pub email: String,
    pub canonical_email: String,
    pub email_verified_at: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct WebPasskeyRow {
    pub id: i64,
    pub web_user_id: i64,
    pub credential_id: String,
    pub public_key_cose: String,
    pub alg: i32,
    pub sign_count: u32,
    pub label: String,
    pub transports: String,
    pub created_at: i64,
    pub last_used_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebUserGameBindingRow {
    pub web_user_id: i64,
    pub game_user_id: i64,
    pub bound_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnouncementRecord {
    pub id: i64,
    pub title: String,
    pub body: String,
    pub banner_path: String,
    pub notification_tab_category: i64,
    pub notification_category: i64,
    pub is_confirmation: bool,
    pub sort_order: i64,
    pub enabled: bool,
    pub posting_at: String,
    pub last_updated_at: String,
    pub start_at: String,
    pub end_at: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginBonusRecord {
    pub login_bonus_id: i64,
    pub title: String,
    pub bonus_type: i64,
    pub layout_type: i64,
    pub start_date: String,
    pub end_date: String,
    pub message_template: String,
    pub background_image_path: String,
    pub cardboard_image_path: String,
    pub logo_image_path: String,
    pub total_days: i64,
    pub is_loop: bool,
    pub sort_order: i64,
    pub details_json: String,
    pub navigation_spine_id: String,
    pub voice_asset_id: String,
    pub send_to_inbox: bool,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserLoginBonusProgressRow {
    pub user_id: i64,
    pub login_bonus_id: i64,
    pub current_login_count: i64,
    pub last_claimed_reset_micros: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CdkeyRecord {
    pub code: String,
    pub title: String,
    pub description: String,
    pub rewards_json: String,
    pub max_uses: i64,
    pub used_count: i64,
    pub per_user_limit: i64,
    pub expires_at: i64,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CdkeyRedemptionRecord {
    pub id: i64,
    pub code: String,
    pub user_id: i64,
    pub redeemed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebShopOfferRecord {
    pub offer_id: i64,
    pub title: String,
    pub description: String,
    pub category: String,
    pub price_label: String,
    pub jewel_shop_item_master_id: i64,
    pub rewards_json: String,
    pub max_claims_per_user: i64,
    pub enabled: bool,
    pub sort_order: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebShopClaimRecord {
    pub id: i64,
    pub offer_id: i64,
    pub user_id: i64,
    pub web_user_id: Option<i64>,
    pub claimed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GachaHistoryRecord {
    pub id: i64,
    pub user_id: i64,
    pub gacha_master_id: i64,
    pub draw_count: i64,
    pub results_json: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GachaUserStateRecord {
    pub user_id: i64,
    pub gacha_master_id: i64,
    pub total_draws: i64,
    pub pity_count: i64,
    pub exchange_points: i64,
    pub daily_free_used_at: i64,
    pub reroll_results_json: String,
    pub selected_things_json: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeagueSeasonRecord {
    pub season_id: i64,
    pub title: String,
    pub start_date: String,
    pub end_date: String,
    pub featured_music_ids_json: String,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeagueScoreRecord {
    pub season_id: i64,
    pub user_id: i64,
    pub music_master_id: i64,
    pub score: i64,
    pub league_class: i64,
    pub party_json: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditionClearPartyRecord {
    pub id: i64,
    pub audition_master_id: i64,
    pub user_id: i64,
    pub score: i64,
    pub party_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MasterdataPatchRecord {
    pub table_name: String,
    pub row_id: i64,
    pub patch_json: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircleChatRecord {
    pub chat_id: i64,
    pub circle_id: String,
    pub user_id: i64,
    pub chat_type: i64,
    pub message: String,
    pub stamp_master_id: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircleReadStateRecord {
    pub circle_id: String,
    pub user_id: i64,
    pub last_read_chat_id: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircleActivityLogRecord {
    pub log_id: i64,
    pub circle_id: String,
    pub user_id: i64,
    pub activity_type: i64,
    pub payload_json: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircleInviteRecord {
    pub circle_id: String,
    pub target_user_id: i64,
    pub inviter_user_id: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircleRequestRecord {
    pub circle_id: String,
    pub user_id: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiRoomRecord {
    pub room_id: String,
    pub key_code: String,
    pub hall_type: i64,
    pub live_setting_master_id: i64,
    pub host_user_id: i64,
    pub status: i64,
    pub is_public: bool,
    pub selected_music_id: i64,
    pub data_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiRoomMemberRecord {
    pub room_id: String,
    pub user_id: i64,
    pub member_id: i64,
    pub is_ready: bool,
    pub difficulty: i64,
    pub data_json: String,
    pub joined_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPhotoRecord {
    pub photo_id: i64,
    pub user_id: i64,
    pub title: String,
    pub file_path: String,
    pub meta_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserAlbumRecord {
    pub album_id: i64,
    pub user_id: i64,
    pub slot_index: i64,
    pub photo_id: Option<i64>,
    pub is_public: bool,
    pub data_json: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeveloperApplicationRecord {
    pub id: i64,
    pub web_user_id: i64,
    pub app_name: String,
    pub description: String,
    pub contact: String,
    pub requested_scopes: String,
    pub status: String,
    pub review_note: String,
    pub rate_limit_per_min: i64,
    pub created_at: i64,
    pub reviewed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeveloperApiKeyRecord {
    pub key_id: i64,
    pub web_user_id: i64,
    pub app_id: i64,
    pub name: String,
    pub key_prefix: String,
    pub key_hash: String,
    pub scopes: String,
    pub enabled: bool,
    pub rate_limit_per_min: i64,
    pub request_count: i64,
    pub last_used_at: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserCustomChartPushRecord {
    pub game_user_id: i64,
    pub chart_id: i64,
    pub pushed_by_web_user_id: i64,
    pub pushed_at: i64,
}

impl Db {
    pub fn mysql_schema_ddl() -> &'static [&'static str] {
        MYSQL_SCHEMA_DDL
    }

    pub fn open_with_config(cfg: &crate::config::AppConfig) -> Result<Self> {
        let url = cfg.database_url.trim();
        if url.is_empty() || url.starts_with("sqlite://") {
            return Self::open(&cfg.db_path());
        }
        if url.starts_with("mysql://") || url.starts_with("mysqls://") {
            #[cfg(feature = "mysql-backend")]
            {
                let pool = crate::db_mysql::connect_and_init(url)?;
                return Ok(Self {
                    backend: DbBackend::Mysql(pool),
                });
            }
            #[cfg(not(feature = "mysql-backend"))]
            {
                anyhow::bail!(
                    "MySQL backend is configured ({url}) but 'mysql-backend' feature is not enabled in this build"
                );
            }
        }
        Self::open(Path::new(url))
    }

    pub fn backend_name(&self) -> &'static str {
        match &self.backend {
            DbBackend::Sqlite(_) => "sqlite",
            #[cfg(feature = "mysql-backend")]
            DbBackend::Mysql(_) => "mysql",
        }
    }

    fn sqlite(&self) -> &Arc<Mutex<Connection>> {
        match &self.backend {
            DbBackend::Sqlite(conn) => conn,
            #[cfg(feature = "mysql-backend")]
            DbBackend::Mysql(_) => unreachable!("called sqlite() on mysql backend"),
        }
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        // Keep memory usage small for iOS NetworkExtension 50 MB limit
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA cache_size = -2000;
            PRAGMA foreign_keys = ON;
            ",
        )?;
        let db = Self {
            backend: DbBackend::Sqlite(Arc::new(Mutex::new(conn))),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.sqlite().lock().unwrap();
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS kv_state (
                k TEXT PRIMARY KEY,
                v TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS accounts (
                user_id INTEGER PRIMARY KEY AUTOINCREMENT,
                credential TEXT UNIQUE NOT NULL,
                api_token TEXT,
                platform TEXT NOT NULL DEFAULT 'Android',
                ban_level INTEGER NOT NULL DEFAULT 0,
                warned_until INTEGER NULL,
                registered_at INTEGER NOT NULL DEFAULT 0,
                last_login_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS hash_user_id (
                hash_user_id TEXT PRIMARY KEY,
                user_id INTEGER NOT NULL UNIQUE
            );

            CREATE TABLE IF NOT EXISTS user_objects (
                user_id INTEGER NOT NULL,
                type_name TEXT NOT NULL,
                row_id INTEGER NOT NULL,
                data_json TEXT NOT NULL,
                PRIMARY KEY (user_id, type_name, row_id)
            );
            CREATE INDEX IF NOT EXISTS idx_user_objects_lookup
                ON user_objects (user_id, type_name);

            CREATE TABLE IF NOT EXISTS user_kv (
                user_id INTEGER NOT NULL,
                k TEXT NOT NULL,
                v TEXT NOT NULL,
                PRIMARY KEY (user_id, k)
            );

            CREATE TABLE IF NOT EXISTS friends (
                user_id INTEGER NOT NULL,
                target_user_id INTEGER NOT NULL,
                status INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (user_id, target_user_id)
            );

            CREATE TABLE IF NOT EXISTS circles (
                circle_id TEXT PRIMARY KEY,
                data_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS circle_members (
                circle_id TEXT NOT NULL,
                user_id INTEGER NOT NULL,
                role INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (circle_id, user_id)
            );

            CREATE TABLE IF NOT EXISTS asset_zip_index (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source_id TEXT NOT NULL,
                source_kind TEXT NOT NULL,
                category TEXT NOT NULL,
                platform TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                zip_location TEXT NOT NULL,
                zip_name TEXT NOT NULL,
                lh_offset INTEGER NOT NULL,
                comp_size INTEGER NOT NULL,
                uncomp_size INTEGER NOT NULL,
                method INTEGER NOT NULL,
                crc32 INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_asset_lookup
                ON asset_zip_index (category, platform, rel_path);
            CREATE INDEX IF NOT EXISTS idx_asset_source
                ON asset_zip_index (source_id);

            CREATE TABLE IF NOT EXISTS asset_cache_lru (
                cache_key TEXT PRIMARY KEY,
                file_path TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                last_accessed INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS custom_charts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                music_id INTEGER NOT NULL,
                difficulty INTEGER NOT NULL,
                filename TEXT NOT NULL,
                title TEXT NOT NULL,
                composer TEXT NOT NULL DEFAULT '',
                lyric_writer TEXT NOT NULL DEFAULT '',
                arranger TEXT NOT NULL DEFAULT '',
                level INTEGER NOT NULL DEFAULT 25,
                note_count INTEGER NOT NULL DEFAULT 0,
                enabled INTEGER NOT NULL DEFAULT 1,
                file_path TEXT NOT NULL,
                music_override_json TEXT NOT NULL DEFAULT '{}',
                live_override_json TEXT NOT NULL DEFAULT '{}',
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0,
                UNIQUE(music_id, filename)
            );
            CREATE INDEX IF NOT EXISTS idx_custom_charts_lookup
                ON custom_charts (music_id, filename, enabled);

            CREATE TABLE IF NOT EXISTS custom_events (
                event_id INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                event_type INTEGER NOT NULL DEFAULT 20,
                start_date TEXT NOT NULL,
                end_date TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                bonus_attribute INTEGER NOT NULL DEFAULT 0,
                point_multiplier REAL NOT NULL DEFAULT 1.0,
                featured_music_ids_json TEXT NOT NULL DEFAULT '[]',
                point_rewards_json TEXT NOT NULL DEFAULT '[]',
                ranking_rewards_json TEXT NOT NULL DEFAULT '[]',
                master_override_json TEXT NOT NULL DEFAULT '{}',
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS custom_event_progress (
                event_id INTEGER NOT NULL,
                user_id INTEGER NOT NULL,
                points INTEGER NOT NULL DEFAULT 0,
                claimed_tiers_json TEXT NOT NULL DEFAULT '[]',
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (event_id, user_id)
            );

            CREATE TABLE IF NOT EXISTS web_users (
                web_user_id INTEGER PRIMARY KEY AUTOINCREMENT,
                username TEXT UNIQUE NOT NULL,
                display_name TEXT NOT NULL DEFAULT '',
                password_hash TEXT NOT NULL,
                disabled INTEGER NOT NULL DEFAULT 0,
                active_game_user_id INTEGER,
                role TEXT NOT NULL DEFAULT 'player',
                email TEXT NOT NULL DEFAULT '',
                canonical_email TEXT NOT NULL DEFAULT '',
                email_verified_at INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS email_verification_codes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                purpose TEXT NOT NULL,
                email TEXT NOT NULL,
                canonical_email TEXT NOT NULL,
                code_hash TEXT NOT NULL,
                client_ip TEXT NOT NULL DEFAULT '',
                attempts INTEGER NOT NULL DEFAULT 0,
                consumed INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_email_codes_lookup
                ON email_verification_codes (canonical_email, purpose, consumed, created_at);
            CREATE INDEX IF NOT EXISTS idx_email_codes_ip
                ON email_verification_codes (client_ip, created_at);

            CREATE TABLE IF NOT EXISTS web_passkeys (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                web_user_id INTEGER NOT NULL,
                credential_id TEXT NOT NULL UNIQUE,
                public_key_cose TEXT NOT NULL,
                alg INTEGER NOT NULL,
                sign_count INTEGER NOT NULL DEFAULT 0,
                label TEXT NOT NULL DEFAULT '',
                transports TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL,
                last_used_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_web_passkeys_user
                ON web_passkeys (web_user_id);

            CREATE TABLE IF NOT EXISTS web_user_game_bindings (
                web_user_id INTEGER UNIQUE NOT NULL,
                game_user_id INTEGER UNIQUE NOT NULL,
                bound_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (web_user_id, game_user_id)
            );
            CREATE INDEX IF NOT EXISTS idx_web_bindings_user
                ON web_user_game_bindings (web_user_id);

            CREATE TABLE IF NOT EXISTS announcements (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                body TEXT NOT NULL DEFAULT '',
                banner_path TEXT NOT NULL DEFAULT '',
                notification_tab_category INTEGER NOT NULL DEFAULT 1,
                notification_category INTEGER NOT NULL DEFAULT 1,
                is_confirmation INTEGER NOT NULL DEFAULT 0,
                sort_order INTEGER NOT NULL DEFAULT 0,
                enabled INTEGER NOT NULL DEFAULT 1,
                posting_at TEXT NOT NULL,
                last_updated_at TEXT NOT NULL,
                start_at TEXT NOT NULL DEFAULT '',
                end_at TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS login_bonuses (
                login_bonus_id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                bonus_type INTEGER NOT NULL DEFAULT 1,
                layout_type INTEGER NOT NULL DEFAULT 1,
                start_date TEXT NOT NULL,
                end_date TEXT NOT NULL DEFAULT '',
                message_template TEXT NOT NULL DEFAULT '',
                background_image_path TEXT NOT NULL DEFAULT '',
                cardboard_image_path TEXT NOT NULL DEFAULT '',
                logo_image_path TEXT NOT NULL DEFAULT '',
                total_days INTEGER NOT NULL DEFAULT 7,
                is_loop INTEGER NOT NULL DEFAULT 1,
                sort_order INTEGER NOT NULL DEFAULT 0,
                details_json TEXT NOT NULL DEFAULT '[]',
                navigation_spine_id TEXT NOT NULL DEFAULT '',
                voice_asset_id TEXT NOT NULL DEFAULT '',
                send_to_inbox INTEGER NOT NULL DEFAULT 0,
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS user_login_bonus_progress (
                user_id INTEGER NOT NULL,
                login_bonus_id INTEGER NOT NULL,
                current_login_count INTEGER NOT NULL DEFAULT 0,
                last_claimed_reset_micros INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (user_id, login_bonus_id)
            );

            CREATE TABLE IF NOT EXISTS cdkeys (
                code TEXT PRIMARY KEY,
                title TEXT NOT NULL DEFAULT '',
                description TEXT NOT NULL DEFAULT '',
                rewards_json TEXT NOT NULL DEFAULT '[]',
                max_uses INTEGER NOT NULL DEFAULT 1,
                used_count INTEGER NOT NULL DEFAULT 0,
                per_user_limit INTEGER NOT NULL DEFAULT 1,
                expires_at INTEGER NOT NULL DEFAULT 0,
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS cdkey_redemptions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                code TEXT NOT NULL,
                user_id INTEGER NOT NULL,
                redeemed_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_cdkey_redemptions_lookup
                ON cdkey_redemptions (code, user_id);

            CREATE TABLE IF NOT EXISTS web_shop_offers (
                offer_id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                category TEXT NOT NULL DEFAULT 'general',
                price_label TEXT NOT NULL DEFAULT 'Free',
                jewel_shop_item_master_id INTEGER NOT NULL DEFAULT 0,
                rewards_json TEXT NOT NULL DEFAULT '[]',
                max_claims_per_user INTEGER NOT NULL DEFAULT 1,
                enabled INTEGER NOT NULL DEFAULT 1,
                sort_order INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS web_shop_claims (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                offer_id INTEGER NOT NULL,
                user_id INTEGER NOT NULL,
                web_user_id INTEGER,
                claimed_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_web_shop_claims_lookup
                ON web_shop_claims (offer_id, user_id);

            CREATE TABLE IF NOT EXISTS gacha_histories (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id INTEGER NOT NULL,
                gacha_master_id INTEGER NOT NULL,
                draw_count INTEGER NOT NULL DEFAULT 1,
                results_json TEXT NOT NULL DEFAULT '[]',
                created_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_gacha_histories_user
                ON gacha_histories (user_id, created_at DESC);

            CREATE TABLE IF NOT EXISTS gacha_user_state (
                user_id INTEGER NOT NULL,
                gacha_master_id INTEGER NOT NULL,
                total_draws INTEGER NOT NULL DEFAULT 0,
                pity_count INTEGER NOT NULL DEFAULT 0,
                exchange_points INTEGER NOT NULL DEFAULT 0,
                daily_free_used_at INTEGER NOT NULL DEFAULT 0,
                reroll_results_json TEXT NOT NULL DEFAULT '[]',
                selected_things_json TEXT NOT NULL DEFAULT '[]',
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (user_id, gacha_master_id)
            );

            CREATE TABLE IF NOT EXISTS league_seasons (
                season_id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                start_date TEXT NOT NULL,
                end_date TEXT NOT NULL,
                featured_music_ids_json TEXT NOT NULL DEFAULT '[]',
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS league_scores (
                season_id INTEGER NOT NULL,
                user_id INTEGER NOT NULL,
                music_master_id INTEGER NOT NULL DEFAULT 0,
                score INTEGER NOT NULL DEFAULT 0,
                league_class INTEGER NOT NULL DEFAULT 1,
                party_json TEXT NOT NULL DEFAULT '{}',
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (season_id, user_id, music_master_id)
            );
            CREATE INDEX IF NOT EXISTS idx_league_scores_rank
                ON league_scores (season_id, score DESC);

            CREATE TABLE IF NOT EXISTS audition_clear_parties (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                audition_master_id INTEGER NOT NULL,
                user_id INTEGER NOT NULL,
                score INTEGER NOT NULL DEFAULT 0,
                party_json TEXT NOT NULL DEFAULT '{}',
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0,
                UNIQUE(audition_master_id, user_id)
            );
            CREATE INDEX IF NOT EXISTS idx_audition_parties_lookup
                ON audition_clear_parties (audition_master_id, score DESC);

            CREATE TABLE IF NOT EXISTS masterdata_patches (
                table_name TEXT NOT NULL,
                row_id INTEGER NOT NULL,
                patch_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (table_name, row_id)
            );

            CREATE TABLE IF NOT EXISTS circle_chats (
                chat_id INTEGER PRIMARY KEY AUTOINCREMENT,
                circle_id TEXT NOT NULL,
                user_id INTEGER NOT NULL,
                chat_type INTEGER NOT NULL DEFAULT 1,
                message TEXT NOT NULL DEFAULT '',
                stamp_master_id INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_circle_chats_lookup
                ON circle_chats (circle_id, chat_id DESC);

            CREATE TABLE IF NOT EXISTS circle_read_state (
                circle_id TEXT NOT NULL,
                user_id INTEGER NOT NULL,
                last_read_chat_id INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (circle_id, user_id)
            );

            CREATE TABLE IF NOT EXISTS circle_activity_logs (
                log_id INTEGER PRIMARY KEY AUTOINCREMENT,
                circle_id TEXT NOT NULL,
                user_id INTEGER NOT NULL,
                activity_type INTEGER NOT NULL DEFAULT 0,
                payload_json TEXT NOT NULL DEFAULT '{}',
                created_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_circle_activity_lookup
                ON circle_activity_logs (circle_id, log_id DESC);

            CREATE TABLE IF NOT EXISTS circle_invites (
                circle_id TEXT NOT NULL,
                target_user_id INTEGER NOT NULL,
                inviter_user_id INTEGER NOT NULL,
                created_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (circle_id, target_user_id)
            );

            CREATE TABLE IF NOT EXISTS circle_requests (
                circle_id TEXT NOT NULL,
                user_id INTEGER NOT NULL,
                created_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (circle_id, user_id)
            );

            CREATE TABLE IF NOT EXISTS multi_rooms (
                room_id TEXT PRIMARY KEY,
                key_code TEXT NOT NULL DEFAULT '',
                hall_type INTEGER NOT NULL DEFAULT 0,
                live_setting_master_id INTEGER NOT NULL DEFAULT 0,
                host_user_id INTEGER NOT NULL,
                status INTEGER NOT NULL DEFAULT 0,
                is_public INTEGER NOT NULL DEFAULT 0,
                selected_music_id INTEGER NOT NULL DEFAULT 0,
                data_json TEXT NOT NULL DEFAULT '{}',
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS multi_room_members (
                room_id TEXT NOT NULL,
                user_id INTEGER NOT NULL,
                member_id INTEGER NOT NULL DEFAULT 0,
                is_ready INTEGER NOT NULL DEFAULT 0,
                difficulty INTEGER NOT NULL DEFAULT 0,
                data_json TEXT NOT NULL DEFAULT '{}',
                joined_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (room_id, user_id)
            );

            CREATE TABLE IF NOT EXISTS user_photos (
                photo_id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id INTEGER NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                file_path TEXT NOT NULL DEFAULT '',
                meta_json TEXT NOT NULL DEFAULT '{}',
                created_at INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_user_photos_user
                ON user_photos (user_id, photo_id DESC);

            CREATE TABLE IF NOT EXISTS user_albums (
                album_id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id INTEGER NOT NULL,
                slot_index INTEGER NOT NULL DEFAULT 0,
                photo_id INTEGER,
                is_public INTEGER NOT NULL DEFAULT 1,
                data_json TEXT NOT NULL DEFAULT '{}',
                updated_at INTEGER NOT NULL DEFAULT 0,
                UNIQUE(user_id, slot_index)
            );

            CREATE TABLE IF NOT EXISTS developer_applications (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                web_user_id INTEGER NOT NULL,
                app_name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                contact TEXT NOT NULL DEFAULT '',
                requested_scopes TEXT NOT NULL DEFAULT 'profile,scores,box',
                status TEXT NOT NULL DEFAULT 'pending',
                review_note TEXT NOT NULL DEFAULT '',
                rate_limit_per_min INTEGER NOT NULL DEFAULT 60,
                created_at INTEGER NOT NULL DEFAULT 0,
                reviewed_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_dev_apps_user
                ON developer_applications (web_user_id);

            CREATE TABLE IF NOT EXISTS developer_api_keys (
                key_id INTEGER PRIMARY KEY AUTOINCREMENT,
                web_user_id INTEGER NOT NULL,
                app_id INTEGER NOT NULL,
                name TEXT NOT NULL DEFAULT 'Default Key',
                key_prefix TEXT NOT NULL,
                key_hash TEXT UNIQUE NOT NULL,
                scopes TEXT NOT NULL DEFAULT 'profile,scores,box',
                enabled INTEGER NOT NULL DEFAULT 1,
                rate_limit_per_min INTEGER NOT NULL DEFAULT 60,
                request_count INTEGER NOT NULL DEFAULT 0,
                last_used_at INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_dev_keys_user
                ON developer_api_keys (web_user_id);
            CREATE INDEX IF NOT EXISTS idx_dev_keys_app
                ON developer_api_keys (app_id);

            CREATE TABLE IF NOT EXISTS user_custom_chart_pushes (
                game_user_id INTEGER NOT NULL,
                chart_id INTEGER NOT NULL,
                pushed_by_web_user_id INTEGER NOT NULL DEFAULT 0,
                pushed_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (game_user_id, chart_id)
            );
            CREATE INDEX IF NOT EXISTS idx_user_chart_pushes_web
                ON user_custom_chart_pushes (pushed_by_web_user_id);
            ",
        )?;

        let _ = conn.execute(
            "CREATE UNIQUE INDEX IF NOT EXISTS uq_web_bindings_web_user ON web_user_game_bindings (web_user_id)",
            [],
        );
        let _ = conn.execute(
            "CREATE UNIQUE INDEX IF NOT EXISTS uq_web_bindings_game_user ON web_user_game_bindings (game_user_id)",
            [],
        );

        // Idempotent incremental columns on custom_charts
        let existing_cols: std::collections::HashSet<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(custom_charts)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            rows.filter_map(Result::ok).collect()
        };
        if !existing_cols.contains("author_web_user_id") {
            conn.execute_batch("ALTER TABLE custom_charts ADD COLUMN author_web_user_id INTEGER;")?;
        }
        if !existing_cols.contains("author_name") {
            conn.execute_batch(
                "ALTER TABLE custom_charts ADD COLUMN author_name TEXT NOT NULL DEFAULT '';",
            )?;
        }
        if !existing_cols.contains("approval_status") {
            conn.execute_batch(
                "ALTER TABLE custom_charts ADD COLUMN approval_status TEXT NOT NULL DEFAULT 'approved';",
            )?;
        }
        if !existing_cols.contains("audio_source_path") {
            conn.execute_batch(
                "ALTER TABLE custom_charts ADD COLUMN audio_source_path TEXT NOT NULL DEFAULT '';",
            )?;
        }
        if !existing_cols.contains("audio_acb_path") {
            conn.execute_batch(
                "ALTER TABLE custom_charts ADD COLUMN audio_acb_path TEXT NOT NULL DEFAULT '';",
            )?;
        }
        if !existing_cols.contains("audio_awb_path") {
            conn.execute_batch(
                "ALTER TABLE custom_charts ADD COLUMN audio_awb_path TEXT NOT NULL DEFAULT '';",
            )?;
        }
        if !existing_cols.contains("audio_status") {
            conn.execute_batch(
                "ALTER TABLE custom_charts ADD COLUMN audio_status TEXT NOT NULL DEFAULT 'none';",
            )?;
        }
        if !existing_cols.contains("audio_error") {
            conn.execute_batch(
                "ALTER TABLE custom_charts ADD COLUMN audio_error TEXT NOT NULL DEFAULT '';",
            )?;
        }

        // Idempotent incremental role column on web_users
        let web_user_cols: std::collections::HashSet<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(web_users)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            rows.filter_map(Result::ok).collect()
        };
        if !web_user_cols.contains("role") {
            conn.execute_batch(
                "ALTER TABLE web_users ADD COLUMN role TEXT NOT NULL DEFAULT 'player';",
            )?;
        }
        if !web_user_cols.contains("email") {
            conn.execute_batch(
                "ALTER TABLE web_users ADD COLUMN email TEXT NOT NULL DEFAULT '';",
            )?;
        }
        if !web_user_cols.contains("canonical_email") {
            conn.execute_batch(
                "ALTER TABLE web_users ADD COLUMN canonical_email TEXT NOT NULL DEFAULT '';",
            )?;
        }
        if !web_user_cols.contains("email_verified_at") {
            conn.execute_batch(
                "ALTER TABLE web_users ADD COLUMN email_verified_at INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        conn.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_web_users_canonical_email
             ON web_users (canonical_email) WHERE canonical_email <> '';",
        )?;

        // Idempotent incremental warned_until column on accounts
        let account_cols: std::collections::HashSet<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(accounts)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            rows.filter_map(Result::ok).collect()
        };
        if !account_cols.contains("warned_until") {
            conn.execute_batch("ALTER TABLE accounts ADD COLUMN warned_until INTEGER NULL;")?;
        }
        Ok(())
    }

    pub fn get_kv(&self, k: &str) -> Result<Option<String>> {
        dispatch_mysql!(self, get_kv, k);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row("SELECT v FROM kv_state WHERE k = ?1", params![k], |r| r.get(0))
            .optional()?)
    }

    pub fn set_kv(&self, k: &str, v: &str) -> Result<()> {
        dispatch_mysql!(self, set_kv, k, v);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO kv_state (k, v) VALUES (?1, ?2)
             ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![k, v],
        )?;
        Ok(())
    }

    // ---- Accounts ----

    pub fn create_account(
        &self,
        credential: &str,
        platform: &str,
        registered_at: i64,
    ) -> Result<i64> {
        dispatch_mysql!(self, create_account, credential, platform, registered_at);
        let conn = self.sqlite().lock().unwrap();
        // Start user_id from 100001 if empty so IDs look realistic and match hash_id expectations
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))?;
        if count == 0 {
            conn.execute(
                "INSERT INTO accounts (user_id, credential, platform, registered_at, last_login_at)
                 VALUES (100001, ?1, ?2, ?3, 0)",
                params![credential, platform, registered_at],
            )?;
            return Ok(100001);
        }
        conn.execute(
            "INSERT INTO accounts (credential, platform, registered_at, last_login_at)
             VALUES (?1, ?2, ?3, 0)",
            params![credential, platform, registered_at],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn add_hash_user_id(&self, hash_id: &str, user_id: i64) -> Result<()> {
        dispatch_mysql!(self, add_hash_user_id, hash_id, user_id);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO hash_user_id (hash_user_id, user_id) VALUES (?1, ?2)",
            params![hash_id, user_id],
        )?;
        Ok(())
    }

    pub fn get_user_id_by_hash(&self, hash_id: &str) -> Result<Option<i64>> {
        dispatch_mysql!(self, get_user_id_by_hash, hash_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT user_id FROM hash_user_id WHERE hash_user_id = ?1",
                params![hash_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn update_account_token(&self, user_id: i64, token: &str) -> Result<()> {
        dispatch_mysql!(self, update_account_token, user_id, token);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "UPDATE accounts SET api_token = ?1 WHERE user_id = ?2",
            params![token, user_id],
        )?;
        Ok(())
    }

    pub fn update_last_login(&self, user_id: i64, ts: i64) -> Result<()> {
        dispatch_mysql!(self, update_last_login, user_id, ts);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "UPDATE accounts SET last_login_at = ?1 WHERE user_id = ?2",
            params![ts, user_id],
        )?;
        Ok(())
    }

    pub fn get_account_by_id(&self, user_id: i64) -> Result<Option<AccountRow>> {
        dispatch_mysql!(self, get_account_by_id, user_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT user_id, credential, api_token, platform, ban_level, registered_at, last_login_at, warned_until
                 FROM accounts WHERE user_id = ?1",
                params![user_id],
                |r| {
                    Ok(AccountRow {
                        user_id: r.get(0)?,
                        credential: r.get(1)?,
                        api_token: r.get(2)?,
                        platform: r.get(3)?,
                        ban_level: r.get(4)?,
                        registered_at: r.get(5)?,
                        last_login_at: r.get(6)?,
                        warned_until: r.get(7)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn get_account_by_credential(&self, cred: &str) -> Result<Option<AccountRow>> {
        dispatch_mysql!(self, get_account_by_credential, cred);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT user_id, credential, api_token, platform, ban_level, registered_at, last_login_at, warned_until
                 FROM accounts WHERE credential = ?1",
                params![cred],
                |r| {
                    Ok(AccountRow {
                        user_id: r.get(0)?,
                        credential: r.get(1)?,
                        api_token: r.get(2)?,
                        platform: r.get(3)?,
                        ban_level: r.get(4)?,
                        registered_at: r.get(5)?,
                        last_login_at: r.get(6)?,
                        warned_until: r.get(7)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn list_account_ids(&self) -> Result<Vec<i64>> {
        dispatch_mysql!(self, list_account_ids);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare("SELECT user_id FROM accounts ORDER BY user_id ASC")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn list_accounts(&self) -> Result<Vec<AccountRow>> {
        dispatch_mysql!(self, list_accounts);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT user_id, credential, api_token, platform, ban_level, registered_at, last_login_at, warned_until
             FROM accounts ORDER BY user_id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AccountRow {
                user_id: r.get(0)?,
                credential: r.get(1)?,
                api_token: r.get(2)?,
                platform: r.get(3)?,
                ban_level: r.get(4)?,
                registered_at: r.get(5)?,
                last_login_at: r.get(6)?,
                warned_until: r.get(7)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn create_account_with_meta(
        &self,
        credential: &str,
        platform: &str,
        ban_level: i64,
        registered_at: i64,
        last_login_at: i64,
    ) -> Result<i64> {
        dispatch_mysql!(
            self,
            create_account_with_meta,
            credential,
            platform,
            ban_level,
            registered_at,
            last_login_at
        );
        let conn = self.sqlite().lock().unwrap();
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))?;
        if count == 0 {
            conn.execute(
                "INSERT INTO accounts (user_id, credential, platform, ban_level, registered_at, last_login_at)
                 VALUES (100001, ?1, ?2, ?3, ?4, ?5)",
                params![credential, platform, ban_level, registered_at, last_login_at],
            )?;
            return Ok(100001);
        }
        conn.execute(
            "INSERT INTO accounts (credential, platform, ban_level, registered_at, last_login_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![credential, platform, ban_level, registered_at, last_login_at],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn get_hash_id_for_user(&self, user_id: i64) -> Result<Option<String>> {
        dispatch_mysql!(self, get_hash_id_for_user, user_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT hash_user_id FROM hash_user_id WHERE user_id = ?1 LIMIT 1",
                params![user_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_account_ban(
        &self,
        user_id: i64,
        ban_level: i64,
        warned_until: Option<i64>,
    ) -> Result<()> {
        dispatch_mysql!(self, set_account_ban, user_id, ban_level, warned_until);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "UPDATE accounts SET ban_level = ?1, warned_until = ?2 WHERE user_id = ?3",
            params![ban_level, warned_until, user_id],
        )?;
        Ok(())
    }

    /// Resolve effective `(ban_level, warned_until)` for an account, automatically
    /// lifting expired timed bans (tiers 1 · Warning and 2 · Suspend).
    pub fn resolve_account_ban(&self, acct: &AccountRow) -> (i64, Option<i64>) {
        if acct.ban_level == 1 || acct.ban_level == 2 {
            if let Some(until) = acct.warned_until {
                if until <= chrono::Utc::now().timestamp() {
                    let _ = self.set_account_ban(acct.user_id, 0, None);
                    if let Ok(Some(mut user_obj)) =
                        self.get_user_object(acct.user_id, "User", acct.user_id)
                    {
                        if let Some(m) = user_obj.as_object_mut() {
                            m.insert("banLevel".to_string(), serde_json::json!(0));
                        }
                        let _ = self.upsert_user_object(acct.user_id, "User", acct.user_id, &user_obj);
                    }
                    return (0, None);
                }
                return (acct.ban_level, Some(until));
            }
            return (acct.ban_level, None);
        }
        (acct.ban_level, None)
    }

    pub fn list_user_object_counts(&self, user_id: i64) -> Result<Vec<(String, i64)>> {
        dispatch_mysql!(self, list_user_object_counts, user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT type_name, COUNT(*) FROM user_objects
             WHERE user_id = ?1 GROUP BY type_name ORDER BY type_name ASC",
        )?;
        let rows = stmt.query_map(params![user_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_all_user_objects_grouped(
        &self,
        user_id: i64,
    ) -> Result<BTreeMap<String, Vec<serde_json::Value>>> {
        dispatch_mysql!(self, get_all_user_objects_grouped, user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT type_name, data_json FROM user_objects
             WHERE user_id = ?1 ORDER BY type_name ASC, row_id ASC",
        )?;
        let rows = stmt.query_map(params![user_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut map: BTreeMap<String, Vec<serde_json::Value>> = BTreeMap::new();
        for row in rows {
            if let Ok((tp, raw)) = row {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    map.entry(tp).or_default().push(val);
                }
            }
        }
        Ok(map)
    }

    pub fn list_user_kv(&self, user_id: i64) -> Result<BTreeMap<String, String>> {
        dispatch_mysql!(self, list_user_kv, user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT k, v FROM user_kv WHERE user_id = ?1 ORDER BY k ASC")?;
        let rows = stmt.query_map(params![user_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = BTreeMap::new();
        for row in rows {
            if let Ok((k, v)) = row {
                out.insert(k, v);
            }
        }
        Ok(out)
    }

    pub fn list_user_friends(&self, user_id: i64) -> Result<Vec<serde_json::Value>> {
        dispatch_mysql!(self, list_user_friends, user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT target_user_id, status, created_at FROM friends
             WHERE user_id = ?1 ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![user_id], |r| {
            Ok(serde_json::json!({
                "target_user_id": r.get::<_, i64>(0)?,
                "status": r.get::<_, i64>(1)?,
                "created_at": r.get::<_, i64>(2)?,
            }))
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn list_user_circles(&self, user_id: i64) -> Result<Vec<serde_json::Value>> {
        dispatch_mysql!(self, list_user_circles, user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT cm.circle_id, cm.role, COALESCE(c.data_json, '{}')
             FROM circle_members cm
             LEFT JOIN circles c ON c.circle_id = cm.circle_id
             WHERE cm.user_id = ?1 ORDER BY cm.circle_id ASC",
        )?;
        let rows = stmt.query_map(params![user_id], |r| {
            let cid: String = r.get(0)?;
            let role: i64 = r.get(1)?;
            let raw: String = r.get(2)?;
            let data: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({}));
            Ok(serde_json::json!({
                "circle_id": cid,
                "role": role,
                "data": data,
            }))
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn delete_user_all_objects(&self, user_id: i64) -> Result<()> {
        dispatch_mysql!(self, delete_user_all_objects, user_id);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM user_objects WHERE user_id = ?1", params![user_id])?;
        tx.execute("DELETE FROM user_kv WHERE user_id = ?1", params![user_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_account_completely(&self, user_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_account_completely, user_id);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let affected = tx.execute("DELETE FROM accounts WHERE user_id = ?1", params![user_id])?;
        tx.execute("DELETE FROM hash_user_id WHERE user_id = ?1", params![user_id])?;
        tx.execute("DELETE FROM user_objects WHERE user_id = ?1", params![user_id])?;
        tx.execute("DELETE FROM user_kv WHERE user_id = ?1", params![user_id])?;
        tx.execute(
            "DELETE FROM friends WHERE user_id = ?1 OR target_user_id = ?1",
            params![user_id],
        )?;
        tx.execute("DELETE FROM circle_members WHERE user_id = ?1", params![user_id])?;
        tx.execute("DELETE FROM web_user_game_bindings WHERE game_user_id = ?1", params![user_id])?;
        tx.execute(
            "UPDATE web_users SET active_game_user_id = NULL WHERE active_game_user_id = ?1",
            params![user_id],
        )?;
        tx.commit()?;
        Ok(affected > 0)
    }

    pub fn replace_user_data_from_bundle(
        &self,
        user_id: i64,
        objects: &BTreeMap<String, Vec<serde_json::Value>>,
        kv: &BTreeMap<String, String>,
    ) -> Result<()> {
        dispatch_mysql!(self, replace_user_data_from_bundle, user_id, objects, kv);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM user_objects WHERE user_id = ?1", params![user_id])?;
        tx.execute("DELETE FROM user_kv WHERE user_id = ?1", params![user_id])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO user_objects (user_id, type_name, row_id, data_json)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(user_id, type_name, row_id) DO UPDATE SET data_json = excluded.data_json",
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
                    stmt.execute(params![user_id, type_name, row_id, json_str])?;
                }
            }
        }
        {
            let mut kv_stmt = tx.prepare(
                "INSERT INTO user_kv (user_id, k, v) VALUES (?1, ?2, ?3)
                 ON CONFLICT(user_id, k) DO UPDATE SET v = excluded.v",
            )?;
            for (k, v) in kv {
                kv_stmt.execute(params![user_id, k, v])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_indexed_music_ids(&self) -> Result<Vec<i64>> {
        dispatch_mysql!(self, list_indexed_music_ids);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT rel_path FROM asset_zip_index
             WHERE category = 'Notations'",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut ids = std::collections::BTreeSet::new();
        for row in rows.flatten() {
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

    pub fn snapshot_sqlite_to_path(&self, dest: &Path) -> Result<()> {
        #[cfg(feature = "mysql-backend")]
        if let DbBackend::Mysql(_) = self.backend {
            anyhow::bail!(
                "SQLite snapshot export is only supported on SQLite backend; use mysqldump or JSON bundle export for MySQL"
            );
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if dest.exists() {
            std::fs::remove_file(dest)?;
        }
        let conn = self.sqlite().lock().unwrap();
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        let dest_str = dest.to_string_lossy().to_string();
        conn.execute("VACUUM INTO ?1", params![dest_str])?;
        Ok(())
    }

    pub fn restore_from_sqlite_path(&self, src: &Path) -> Result<()> {
        #[cfg(feature = "mysql-backend")]
        if let DbBackend::Mysql(_) = self.backend {
            anyhow::bail!(
                "SQLite restore is only supported on SQLite backend; use JSON bundle import for MySQL"
            );
        }
        let src_conn = Connection::open_with_flags(
            src,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let quick_check: String =
            src_conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if quick_check != "ok" {
            anyhow::bail!("SQLite quick_check failed: {quick_check}");
        }
        let has_accounts: i64 = src_conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='accounts'",
            [],
            |r| r.get(0),
        )?;
        if has_accounts == 0 {
            anyhow::bail!("SQLite database missing 'accounts' table");
        }

        {
            let mut dst_conn = self.sqlite().lock().unwrap();
            let _ = dst_conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            let backup = rusqlite::backup::Backup::new(&src_conn, &mut *dst_conn)?;
            backup.run_to_completion(200, std::time::Duration::from_millis(1), None)?;
        }
        drop(src_conn);
        self.init_schema()?;
        Ok(())
    }

    // ---- Generic user_objects JSON store ----

    pub fn upsert_user_object(
        &self,
        user_id: i64,
        type_name: &str,
        row_id: i64,
        data: &serde_json::Value,
    ) -> Result<()> {
        dispatch_mysql!(self, upsert_user_object, user_id, type_name, row_id, data);
        let conn = self.sqlite().lock().unwrap();
        let json_str = serde_json::to_string(data)?;
        conn.execute(
            "INSERT INTO user_objects (user_id, type_name, row_id, data_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(user_id, type_name, row_id) DO UPDATE SET data_json = excluded.data_json",
            params![user_id, type_name, row_id, json_str],
        )?;
        Ok(())
    }

    pub fn upsert_user_objects_batch(
        &self,
        user_id: i64,
        items: &[(String, i64, serde_json::Value)],
    ) -> Result<()> {
        dispatch_mysql!(self, upsert_user_objects_batch, user_id, items);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO user_objects (user_id, type_name, row_id, data_json)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(user_id, type_name, row_id) DO UPDATE SET data_json = excluded.data_json",
            )?;
            for (type_name, row_id, data) in items {
                let json_str = serde_json::to_string(data)?;
                stmt.execute(params![user_id, type_name, row_id, json_str])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_user_objects(
        &self,
        user_id: i64,
        type_name: &str,
    ) -> Result<Vec<serde_json::Value>> {
        dispatch_mysql!(self, get_user_objects, user_id, type_name);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT data_json FROM user_objects
             WHERE user_id = ?1 AND type_name = ?2
             ORDER BY row_id ASC",
        )?;
        let rows = stmt.query_map(params![user_id, type_name], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            if let Ok(s) = row {
                if let Ok(v) = serde_json::from_str(&s) {
                    out.push(v);
                }
            }
        }
        Ok(out)
    }

    pub fn get_user_object(
        &self,
        user_id: i64,
        type_name: &str,
        row_id: i64,
    ) -> Result<Option<serde_json::Value>> {
        dispatch_mysql!(self, get_user_object, user_id, type_name, row_id);
        let conn = self.sqlite().lock().unwrap();
        let s: Option<String> = conn
            .query_row(
                "SELECT data_json FROM user_objects
                 WHERE user_id = ?1 AND type_name = ?2 AND row_id = ?3",
                params![user_id, type_name, row_id],
                |r| r.get(0),
            )
            .optional()?;
        match s {
            Some(txt) => Ok(Some(serde_json::from_str(&txt)?)),
            None => Ok(None),
        }
    }

    pub fn delete_user_object(&self, user_id: i64, type_name: &str, row_id: i64) -> Result<()> {
        dispatch_mysql!(self, delete_user_object, user_id, type_name, row_id);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "DELETE FROM user_objects WHERE user_id = ?1 AND type_name = ?2 AND row_id = ?3",
            params![user_id, type_name, row_id],
        )?;
        Ok(())
    }

    pub fn next_user_object_id(&self, user_id: i64, type_name: &str) -> Result<i64> {
        dispatch_mysql!(self, next_user_object_id, user_id, type_name);
        let conn = self.sqlite().lock().unwrap();
        let max_id: Option<i64> = conn
            .query_row(
                "SELECT MAX(row_id) FROM user_objects WHERE user_id = ?1 AND type_name = ?2",
                params![user_id, type_name],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(max_id.unwrap_or(0) + 1)
    }

    pub fn get_user_kv(&self, user_id: i64, k: &str) -> Result<Option<String>> {
        dispatch_mysql!(self, get_user_kv, user_id, k);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT v FROM user_kv WHERE user_id = ?1 AND k = ?2",
                params![user_id, k],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_user_kv(&self, user_id: i64, k: &str, v: &str) -> Result<()> {
        dispatch_mysql!(self, set_user_kv, user_id, k, v);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO user_kv (user_id, k, v) VALUES (?1, ?2, ?3)
             ON CONFLICT(user_id, k) DO UPDATE SET v = excluded.v",
            params![user_id, k, v],
        )?;
        Ok(())
    }

    pub fn delete_user_kv(&self, user_id: i64, k: &str) -> Result<()> {
        dispatch_mysql!(self, delete_user_kv, user_id, k);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "DELETE FROM user_kv WHERE user_id = ?1 AND k = ?2",
            params![user_id, k],
        )?;
        Ok(())
    }

    // ---- Asset ZIP Index ----

    pub fn clear_asset_index_for_source(&self, source_id: &str) -> Result<()> {
        dispatch_mysql!(self, clear_asset_index_for_source, source_id);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "DELETE FROM asset_zip_index WHERE source_id = ?1",
            params![source_id],
        )?;
        Ok(())
    }

    pub fn clear_all_asset_index(&self) -> Result<()> {
        dispatch_mysql!(self, clear_all_asset_index);
        let conn = self.sqlite().lock().unwrap();
        conn.execute("DELETE FROM asset_zip_index", [])?;
        Ok(())
    }

    pub fn insert_asset_entries(&self, entries: &[AssetZipEntryRecord]) -> Result<()> {
        dispatch_mysql!(self, insert_asset_entries, entries);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO asset_zip_index (
                    source_id, source_kind, category, platform, rel_path,
                    zip_location, zip_name, lh_offset, comp_size, uncomp_size, method, crc32
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for e in entries {
                stmt.execute(params![
                    e.source_id,
                    e.source_kind,
                    e.category,
                    e.platform,
                    e.rel_path,
                    e.zip_location,
                    e.zip_name,
                    e.lh_offset as i64,
                    e.comp_size as i64,
                    e.uncomp_size as i64,
                    e.method as i64,
                    e.crc32 as i64,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn find_asset_entry(
        &self,
        category: &str,
        platform: &str,
        rel_path: &str,
    ) -> Result<Option<AssetZipEntryRecord>> {
        dispatch_mysql!(self, find_asset_entry, category, platform, rel_path);
        let conn = self.sqlite().lock().unwrap();
        // Prefer local source_kind over remote
        Ok(conn
            .query_row(
                "SELECT id, source_id, source_kind, category, platform, rel_path,
                        zip_location, zip_name, lh_offset, comp_size, uncomp_size, method, crc32
                 FROM asset_zip_index
                 WHERE category = ?1 AND platform = ?2 AND rel_path = ?3
                 ORDER BY CASE WHEN source_kind = 'local' THEN 0 ELSE 1 END, id ASC
                 LIMIT 1",
                params![category, platform, rel_path],
                |r| {
                    Ok(AssetZipEntryRecord {
                        id: r.get(0)?,
                        source_id: r.get(1)?,
                        source_kind: r.get(2)?,
                        category: r.get(3)?,
                        platform: r.get(4)?,
                        rel_path: r.get(5)?,
                        zip_location: r.get(6)?,
                        zip_name: r.get(7)?,
                        lh_offset: r.get::<_, i64>(8)? as u64,
                        comp_size: r.get::<_, i64>(9)? as u64,
                        uncomp_size: r.get::<_, i64>(10)? as u64,
                        method: r.get::<_, i64>(11)? as u16,
                        crc32: r.get::<_, i64>(12)? as u32,
                    })
                },
            )
            .optional()?)
    }

    pub fn find_first_by_category(
        &self,
        category: &str,
        platform: &str,
    ) -> Result<Option<AssetZipEntryRecord>> {
        dispatch_mysql!(self, find_first_by_category, category, platform);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT id, source_id, source_kind, category, platform, rel_path,
                        zip_location, zip_name, lh_offset, comp_size, uncomp_size, method, crc32
                 FROM asset_zip_index
                 WHERE category = ?1 AND platform = ?2
                 ORDER BY CASE WHEN source_kind = 'local' THEN 0 ELSE 1 END, id ASC
                 LIMIT 1",
                params![category, platform],
                |r| {
                    Ok(AssetZipEntryRecord {
                        id: r.get(0)?,
                        source_id: r.get(1)?,
                        source_kind: r.get(2)?,
                        category: r.get(3)?,
                        platform: r.get(4)?,
                        rel_path: r.get(5)?,
                        zip_location: r.get(6)?,
                        zip_name: r.get(7)?,
                        lh_offset: r.get::<_, i64>(8)? as u64,
                        comp_size: r.get::<_, i64>(9)? as u64,
                        uncomp_size: r.get::<_, i64>(10)? as u64,
                        method: r.get::<_, i64>(11)? as u16,
                        crc32: r.get::<_, i64>(12)? as u32,
                    })
                },
            )
            .optional()?)
    }

    pub fn asset_index_stats(&self) -> Result<Vec<(String, String, i64)>> {
        dispatch_mysql!(self, asset_index_stats);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT category, platform, COUNT(*) FROM asset_zip_index GROUP BY category, platform ORDER BY category, platform",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    // ---- LRU Cache metadata ----

    pub fn touch_cache_entry(&self, cache_key: &str, file_path: &str, size_bytes: u64, now: i64) -> Result<()> {
        dispatch_mysql!(self, touch_cache_entry, cache_key, file_path, size_bytes, now);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO asset_cache_lru (cache_key, file_path, size_bytes, last_accessed)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(cache_key) DO UPDATE SET
               file_path = excluded.file_path,
               size_bytes = excluded.size_bytes,
               last_accessed = excluded.last_accessed",
            params![cache_key, file_path, size_bytes as i64, now],
        )?;
        Ok(())
    }

    pub fn total_cache_bytes(&self) -> Result<u64> {
        dispatch_mysql!(self, total_cache_bytes);
        let conn = self.sqlite().lock().unwrap();
        let total: Option<i64> = conn.query_row(
            "SELECT SUM(size_bytes) FROM asset_cache_lru",
            [],
            |r| r.get(0),
        )?;
        Ok(total.unwrap_or(0).max(0) as u64)
    }

    pub fn evict_lru_until(&self, max_bytes: u64) -> Result<Vec<String>> {
        dispatch_mysql!(self, evict_lru_until, max_bytes);
        let conn = self.sqlite().lock().unwrap();
        let mut total: i64 = conn
            .query_row("SELECT COALESCE(SUM(size_bytes), 0) FROM asset_cache_lru", [], |r| r.get(0))?;
        let mut removed_paths = Vec::new();
        if total as u64 <= max_bytes {
            return Ok(removed_paths);
        }
        let mut stmt = conn.prepare(
            "SELECT cache_key, file_path, size_bytes FROM asset_cache_lru ORDER BY last_accessed ASC",
        )?;
        let entries: Vec<(String, String, i64)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        for (k, p, sz) in entries {
            if total as u64 <= max_bytes {
                break;
            }
            conn.execute("DELETE FROM asset_cache_lru WHERE cache_key = ?1", params![k])?;
            removed_paths.push(p);
            total -= sz;
        }
        Ok(removed_paths)
    }

    pub fn clear_cache_table(&self) -> Result<Vec<String>> {
        dispatch_mysql!(self, clear_cache_table);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare("SELECT file_path FROM asset_cache_lru")?;
        let paths: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        conn.execute("DELETE FROM asset_cache_lru", [])?;
        Ok(paths)
    }

    // ---- Custom Charts ----

    fn map_custom_chart_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CustomChartRecord> {
        Ok(CustomChartRecord {
            id: r.get(0)?,
            music_id: r.get(1)?,
            difficulty: r.get(2)?,
            filename: r.get(3)?,
            title: r.get(4)?,
            composer: r.get(5)?,
            lyric_writer: r.get(6)?,
            arranger: r.get(7)?,
            level: r.get(8)?,
            note_count: r.get(9)?,
            enabled: r.get::<_, i64>(10)? != 0,
            file_path: r.get(11)?,
            music_override_json: r.get(12)?,
            live_override_json: r.get(13)?,
            created_at: r.get(14)?,
            updated_at: r.get(15)?,
        })
    }

    pub fn upsert_custom_chart(&self, rec: &CustomChartRecord) -> Result<i64> {
        dispatch_mysql!(self, upsert_custom_chart, rec);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO custom_charts (
                music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                level, note_count, enabled, file_path, music_override_json, live_override_json,
                created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(music_id, filename) DO UPDATE SET
                difficulty = excluded.difficulty,
                title = excluded.title,
                composer = excluded.composer,
                lyric_writer = excluded.lyric_writer,
                arranger = excluded.arranger,
                level = excluded.level,
                note_count = excluded.note_count,
                enabled = excluded.enabled,
                file_path = excluded.file_path,
                music_override_json = excluded.music_override_json,
                live_override_json = excluded.live_override_json,
                updated_at = excluded.updated_at",
            params![
                rec.music_id,
                rec.difficulty,
                rec.filename,
                rec.title,
                rec.composer,
                rec.lyric_writer,
                rec.arranger,
                rec.level,
                rec.note_count,
                if rec.enabled { 1 } else { 0 },
                rec.file_path,
                rec.music_override_json,
                rec.live_override_json,
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        let id: i64 = conn.query_row(
            "SELECT id FROM custom_charts WHERE music_id = ?1 AND filename = ?2",
            params![rec.music_id, rec.filename],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    pub fn list_custom_charts(&self) -> Result<Vec<CustomChartRecord>> {
        dispatch_mysql!(self, list_custom_charts);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                    level, note_count, enabled, file_path, music_override_json, live_override_json,
                    created_at, updated_at
             FROM custom_charts ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], Self::map_custom_chart_row)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_custom_chart(&self, id: i64) -> Result<Option<CustomChartRecord>> {
        dispatch_mysql!(self, get_custom_chart, id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                        level, note_count, enabled, file_path, music_override_json, live_override_json,
                        created_at, updated_at
                 FROM custom_charts WHERE id = ?1",
                params![id],
                Self::map_custom_chart_row,
            )
            .optional()?)
    }

    pub fn find_enabled_custom_chart(
        &self,
        music_id: i64,
        filename: &str,
    ) -> Result<Option<CustomChartRecord>> {
        dispatch_mysql!(self, find_enabled_custom_chart, music_id, filename);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                        level, note_count, enabled, file_path, music_override_json, live_override_json,
                        created_at, updated_at
                 FROM custom_charts
                 WHERE music_id = ?1 AND filename = ?2 AND enabled = 1 AND approval_status = 'approved'
                 LIMIT 1",
                params![music_id, filename],
                Self::map_custom_chart_row,
            )
            .optional()?)
    }

    pub fn list_approved_enabled_custom_charts(&self) -> Result<Vec<CustomChartRecord>> {
        dispatch_mysql!(self, list_approved_enabled_custom_charts);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                    level, note_count, enabled, file_path, music_override_json, live_override_json,
                    created_at, updated_at
             FROM custom_charts
             WHERE enabled = 1 AND approval_status = 'approved'
             ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], Self::map_custom_chart_row)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    fn map_custom_chart_detail_row(
        r: &rusqlite::Row<'_>,
    ) -> rusqlite::Result<CustomChartDetailRecord> {
        Ok(CustomChartDetailRecord {
            id: r.get(0)?,
            music_id: r.get(1)?,
            difficulty: r.get(2)?,
            filename: r.get(3)?,
            title: r.get(4)?,
            composer: r.get(5)?,
            lyric_writer: r.get(6)?,
            arranger: r.get(7)?,
            level: r.get(8)?,
            note_count: r.get(9)?,
            enabled: r.get::<_, i64>(10)? != 0,
            file_path: r.get(11)?,
            music_override_json: r.get(12)?,
            live_override_json: r.get(13)?,
            author_web_user_id: r.get(14)?,
            author_name: r.get(15)?,
            approval_status: r.get(16)?,
            audio_source_path: r.get(17)?,
            audio_acb_path: r.get(18)?,
            audio_awb_path: r.get(19)?,
            audio_status: r.get(20)?,
            audio_error: r.get(21)?,
            created_at: r.get(22)?,
            updated_at: r.get(23)?,
        })
    }

    pub fn list_custom_charts_with_meta(
        &self,
        approval_status: Option<&str>,
        author_web_user_id: Option<i64>,
    ) -> Result<Vec<CustomChartDetailRecord>> {
        dispatch_mysql!(
            self,
            list_custom_charts_with_meta,
            approval_status,
            author_web_user_id
        );
        let conn = self.sqlite().lock().unwrap();
        let mut sql = String::from(
            "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                    level, note_count, enabled, file_path, music_override_json, live_override_json,
                    author_web_user_id, author_name, approval_status,
                    audio_source_path, audio_acb_path, audio_awb_path, audio_status, audio_error,
                    created_at, updated_at
             FROM custom_charts WHERE 1=1",
        );
        let mut binds: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(st) = approval_status {
            binds.push(rusqlite::types::Value::from(st.to_string()));
            sql.push_str(&format!(" AND approval_status = ?{}", binds.len()));
        }
        if let Some(wid) = author_web_user_id {
            binds.push(rusqlite::types::Value::from(wid));
            sql.push_str(&format!(" AND author_web_user_id = ?{}", binds.len()));
        }
        sql.push_str(" ORDER BY updated_at DESC, id DESC");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            rusqlite::params_from_iter(binds.iter()),
            Self::map_custom_chart_detail_row,
        )?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_custom_chart_with_meta(&self, id: i64) -> Result<Option<CustomChartDetailRecord>> {
        dispatch_mysql!(self, get_custom_chart_with_meta, id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT id, music_id, difficulty, filename, title, composer, lyric_writer, arranger,
                        level, note_count, enabled, file_path, music_override_json, live_override_json,
                        author_web_user_id, author_name, approval_status,
                        audio_source_path, audio_acb_path, audio_awb_path, audio_status, audio_error,
                        created_at, updated_at
                 FROM custom_charts WHERE id = ?1",
                params![id],
                Self::map_custom_chart_detail_row,
            )
            .optional()?)
    }

    pub fn get_custom_chart_detail(&self, id: i64) -> Result<Option<CustomChartDetailRecord>> {
        self.get_custom_chart_with_meta(id)
    }

    pub fn update_custom_chart_audio(
        &self,
        chart_id: i64,
        source_path: &str,
        acb_path: &str,
        awb_path: &str,
        status: &str,
        error: &str,
    ) -> Result<bool> {
        dispatch_mysql!(
            self,
            update_custom_chart_audio,
            chart_id,
            source_path,
            acb_path,
            awb_path,
            status,
            error
        );
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE custom_charts
             SET audio_source_path = ?1,
                 audio_acb_path = ?2,
                 audio_awb_path = ?3,
                 audio_status = ?4,
                 audio_error = ?5
             WHERE id = ?6",
            params![source_path, acb_path, awb_path, status, error, chart_id],
        )?;
        Ok(affected > 0)
    }

    pub fn find_approved_chart_audio_by_music(
        &self,
        music_id: i64,
    ) -> Result<Option<(String, String)>> {
        dispatch_mysql!(self, find_approved_chart_audio_by_music, music_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT audio_acb_path, audio_awb_path
                 FROM custom_charts
                 WHERE music_id = ?1
                   AND enabled = 1
                   AND approval_status = 'approved'
                   AND audio_status = 'converted'
                 ORDER BY id DESC
                 LIMIT 1",
                params![music_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?)
    }

    pub fn set_custom_chart_submission_meta(
        &self,
        id: i64,
        author_web_user_id: Option<i64>,
        author_name: &str,
        approval_status: &str,
    ) -> Result<bool> {
        dispatch_mysql!(
            self,
            set_custom_chart_submission_meta,
            id,
            author_web_user_id,
            author_name,
            approval_status
        );
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE custom_charts
             SET author_web_user_id = ?1, author_name = ?2, approval_status = ?3
             WHERE id = ?4",
            params![author_web_user_id, author_name, approval_status, id],
        )?;
        Ok(affected > 0)
    }

    pub fn set_custom_chart_approval(
        &self,
        id: i64,
        approval_status: &str,
        enabled: bool,
        now: i64,
    ) -> Result<bool> {
        dispatch_mysql!(self, set_custom_chart_approval, id, approval_status, enabled, now);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE custom_charts
             SET approval_status = ?1, enabled = ?2, updated_at = ?3
             WHERE id = ?4",
            params![approval_status, if enabled { 1 } else { 0 }, now, id],
        )?;
        Ok(affected > 0)
    }

    pub fn set_custom_chart_enabled(&self, id: i64, enabled: bool, now: i64) -> Result<bool> {
        dispatch_mysql!(self, set_custom_chart_enabled, id, enabled, now);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE custom_charts SET enabled = ?1, updated_at = ?2 WHERE id = ?3",
            params![if enabled { 1 } else { 0 }, now, id],
        )?;
        Ok(affected > 0)
    }

    pub fn delete_custom_chart(&self, id: i64) -> Result<Option<CustomChartRecord>> {
        dispatch_mysql!(self, delete_custom_chart, id);
        let existing = self.get_custom_chart(id)?;
        if existing.is_some() {
            let conn = self.sqlite().lock().unwrap();
            conn.execute("DELETE FROM custom_charts WHERE id = ?1", params![id])?;
        }
        Ok(existing)
    }

    // ---- Custom Events & Progress ----

    fn map_custom_event_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CustomEventRecord> {
        Ok(CustomEventRecord {
            event_id: r.get(0)?,
            name: r.get(1)?,
            description: r.get(2)?,
            event_type: r.get(3)?,
            start_date: r.get(4)?,
            end_date: r.get(5)?,
            enabled: r.get::<_, i64>(6)? != 0,
            bonus_attribute: r.get(7)?,
            point_multiplier: r.get(8)?,
            featured_music_ids_json: r.get(9)?,
            point_rewards_json: r.get(10)?,
            ranking_rewards_json: r.get(11)?,
            master_override_json: r.get(12)?,
            created_at: r.get(13)?,
            updated_at: r.get(14)?,
        })
    }

    pub fn next_custom_event_id(&self) -> Result<i64> {
        dispatch_mysql!(self, next_custom_event_id);
        let conn = self.sqlite().lock().unwrap();
        let max_id: Option<i64> = conn
            .query_row("SELECT MAX(event_id) FROM custom_events", [], |r| r.get(0))
            .optional()?
            .flatten();
        Ok(max_id.unwrap_or(900_000).max(900_000) + 1)
    }

    pub fn upsert_custom_event(&self, ev: &CustomEventRecord) -> Result<()> {
        dispatch_mysql!(self, upsert_custom_event, ev);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO custom_events (
                event_id, name, description, event_type, start_date, end_date,
                enabled, bonus_attribute, point_multiplier, featured_music_ids_json,
                point_rewards_json, ranking_rewards_json, master_override_json,
                created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(event_id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                event_type = excluded.event_type,
                start_date = excluded.start_date,
                end_date = excluded.end_date,
                enabled = excluded.enabled,
                bonus_attribute = excluded.bonus_attribute,
                point_multiplier = excluded.point_multiplier,
                featured_music_ids_json = excluded.featured_music_ids_json,
                point_rewards_json = excluded.point_rewards_json,
                ranking_rewards_json = excluded.ranking_rewards_json,
                master_override_json = excluded.master_override_json,
                updated_at = excluded.updated_at",
            params![
                ev.event_id,
                ev.name,
                ev.description,
                ev.event_type,
                ev.start_date,
                ev.end_date,
                if ev.enabled { 1 } else { 0 },
                ev.bonus_attribute,
                ev.point_multiplier,
                ev.featured_music_ids_json,
                ev.point_rewards_json,
                ev.ranking_rewards_json,
                ev.master_override_json,
                ev.created_at,
                ev.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_custom_events(&self) -> Result<Vec<CustomEventRecord>> {
        dispatch_mysql!(self, list_custom_events);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT event_id, name, description, event_type, start_date, end_date,
                    enabled, bonus_attribute, point_multiplier, featured_music_ids_json,
                    point_rewards_json, ranking_rewards_json, master_override_json,
                    created_at, updated_at
             FROM custom_events ORDER BY event_id DESC",
        )?;
        let rows = stmt.query_map([], Self::map_custom_event_row)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_custom_event(&self, event_id: i64) -> Result<Option<CustomEventRecord>> {
        dispatch_mysql!(self, get_custom_event, event_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT event_id, name, description, event_type, start_date, end_date,
                        enabled, bonus_attribute, point_multiplier, featured_music_ids_json,
                        point_rewards_json, ranking_rewards_json, master_override_json,
                        created_at, updated_at
                 FROM custom_events WHERE event_id = ?1",
                params![event_id],
                Self::map_custom_event_row,
            )
            .optional()?)
    }

    pub fn set_custom_event_enabled(
        &self,
        event_id: i64,
        enabled: bool,
        now: i64,
    ) -> Result<bool> {
        dispatch_mysql!(self, set_custom_event_enabled, event_id, enabled, now);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE custom_events SET enabled = ?1, updated_at = ?2 WHERE event_id = ?3",
            params![if enabled { 1 } else { 0 }, now, event_id],
        )?;
        Ok(affected > 0)
    }

    pub fn delete_custom_event(&self, event_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_custom_event, event_id);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let affected = tx.execute(
            "DELETE FROM custom_events WHERE event_id = ?1",
            params![event_id],
        )?;
        tx.execute(
            "DELETE FROM custom_event_progress WHERE event_id = ?1",
            params![event_id],
        )?;
        tx.commit()?;
        Ok(affected > 0)
    }

    pub fn get_event_progress(
        &self,
        event_id: i64,
        user_id: i64,
    ) -> Result<Option<CustomEventProgressRecord>> {
        dispatch_mysql!(self, get_event_progress, event_id, user_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT event_id, user_id, points, claimed_tiers_json, updated_at
                 FROM custom_event_progress WHERE event_id = ?1 AND user_id = ?2",
                params![event_id, user_id],
                |r| {
                    Ok(CustomEventProgressRecord {
                        event_id: r.get(0)?,
                        user_id: r.get(1)?,
                        points: r.get(2)?,
                        claimed_tiers_json: r.get(3)?,
                        updated_at: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn upsert_event_progress(&self, prog: &CustomEventProgressRecord) -> Result<()> {
        dispatch_mysql!(self, upsert_event_progress, prog);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO custom_event_progress (event_id, user_id, points, claimed_tiers_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(event_id, user_id) DO UPDATE SET
                points = excluded.points,
                claimed_tiers_json = excluded.claimed_tiers_json,
                updated_at = excluded.updated_at",
            params![
                prog.event_id,
                prog.user_id,
                prog.points,
                prog.claimed_tiers_json,
                prog.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_event_leaderboard(&self, event_id: i64) -> Result<Vec<CustomEventProgressRecord>> {
        dispatch_mysql!(self, list_event_leaderboard, event_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT event_id, user_id, points, claimed_tiers_json, updated_at
             FROM custom_event_progress
             WHERE event_id = ?1
             ORDER BY points DESC, updated_at ASC",
        )?;
        let rows = stmt.query_map(params![event_id], |r| {
            Ok(CustomEventProgressRecord {
                event_id: r.get(0)?,
                user_id: r.get(1)?,
                points: r.get(2)?,
                claimed_tiers_json: r.get(3)?,
                updated_at: r.get(4)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    // ---- Web Users & Game Account Bindings ----

    fn map_web_user_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<WebUserRow> {
        let raw_role: Option<String> = r.get(8)?;
        let role = raw_role
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "player".to_string());
        Ok(WebUserRow {
            web_user_id: r.get(0)?,
            username: r.get(1)?,
            display_name: r.get(2)?,
            password_hash: r.get(3)?,
            disabled: r.get::<_, i64>(4)? != 0,
            active_game_user_id: r.get(5)?,
            role,
            created_at: r.get(6)?,
            updated_at: r.get(7)?,
            email: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
            canonical_email: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
            email_verified_at: r.get::<_, Option<i64>>(11)?.unwrap_or(0),
        })
    }

    pub fn create_web_user(
        &self,
        username: &str,
        display_name: &str,
        password_hash: &str,
        now: i64,
    ) -> Result<i64> {
        dispatch_mysql!(self, create_web_user, username, display_name, password_hash, now);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO web_users (username, display_name, password_hash, disabled, active_game_user_id, role, email, canonical_email, email_verified_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, NULL, 'player', '', '', 0, ?4, ?4)",
            params![username, display_name, password_hash, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn get_web_user_by_id(&self, web_user_id: i64) -> Result<Option<WebUserRow>> {
        dispatch_mysql!(self, get_web_user_by_id, web_user_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT web_user_id, username, display_name, password_hash, disabled, active_game_user_id, created_at, updated_at, role, email, canonical_email, email_verified_at
                 FROM web_users WHERE web_user_id = ?1",
                params![web_user_id],
                Self::map_web_user_row,
            )
            .optional()?)
    }

    pub fn get_web_user_by_username(&self, username: &str) -> Result<Option<WebUserRow>> {
        dispatch_mysql!(self, get_web_user_by_username, username);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT web_user_id, username, display_name, password_hash, disabled, active_game_user_id, created_at, updated_at, role, email, canonical_email, email_verified_at
                 FROM web_users WHERE username = ?1",
                params![username],
                Self::map_web_user_row,
            )
            .optional()?)
    }

    pub fn get_web_user_by_canonical_email(&self, canonical_email: &str) -> Result<Option<WebUserRow>> {
        dispatch_mysql!(self, get_web_user_by_canonical_email, canonical_email);
        if canonical_email.trim().is_empty() {
            return Ok(None);
        }
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT web_user_id, username, display_name, password_hash, disabled, active_game_user_id, created_at, updated_at, role, email, canonical_email, email_verified_at
                 FROM web_users WHERE canonical_email = ?1",
                params![canonical_email],
                Self::map_web_user_row,
            )
            .optional()?)
    }

    pub fn update_web_user_email(
        &self,
        web_user_id: i64,
        email: &str,
        canonical_email: &str,
        verified_at: i64,
        now: i64,
    ) -> Result<bool> {
        dispatch_mysql!(self, update_web_user_email, web_user_id, email, canonical_email, verified_at, now);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE web_users SET email = ?1, canonical_email = ?2, email_verified_at = ?3, updated_at = ?4 WHERE web_user_id = ?5",
            params![email, canonical_email, verified_at, now, web_user_id],
        )?;
        Ok(affected > 0)
    }

    pub fn latest_email_code_created_at(&self, canonical_email: &str, purpose: &str) -> Result<Option<i64>> {
        dispatch_mysql!(self, latest_email_code_created_at, canonical_email, purpose);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT created_at FROM email_verification_codes
                 WHERE canonical_email = ?1 AND purpose = ?2
                 ORDER BY id DESC LIMIT 1",
                params![canonical_email, purpose],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn count_recent_email_codes_by_email(&self, canonical_email: &str, since_micros: i64) -> Result<i64> {
        dispatch_mysql!(self, count_recent_email_codes_by_email, canonical_email, since_micros);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn.query_row(
            "SELECT COUNT(*) FROM email_verification_codes
             WHERE canonical_email = ?1 AND created_at >= ?2",
            params![canonical_email, since_micros],
            |r| r.get(0),
        )?)
    }

    pub fn count_recent_email_codes_by_ip(&self, client_ip: &str, since_micros: i64) -> Result<i64> {
        dispatch_mysql!(self, count_recent_email_codes_by_ip, client_ip, since_micros);
        if client_ip.trim().is_empty() {
            return Ok(0);
        }
        let conn = self.sqlite().lock().unwrap();
        Ok(conn.query_row(
            "SELECT COUNT(*) FROM email_verification_codes
             WHERE client_ip = ?1 AND created_at >= ?2",
            params![client_ip, since_micros],
            |r| r.get(0),
        )?)
    }

    pub fn insert_email_verification_code(
        &self,
        purpose: &str,
        email: &str,
        canonical_email: &str,
        code_hash: &str,
        client_ip: &str,
        created_at: i64,
        expires_at: i64,
    ) -> Result<i64> {
        dispatch_mysql!(
            self,
            insert_email_verification_code,
            purpose,
            email,
            canonical_email,
            code_hash,
            client_ip,
            created_at,
            expires_at
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO email_verification_codes (purpose, email, canonical_email, code_hash, client_ip, attempts, consumed, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6, ?7)",
            params![purpose, email, canonical_email, code_hash, client_ip, created_at, expires_at],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn verify_and_consume_email_code(
        &self,
        purpose: &str,
        canonical_email: &str,
        code_hash: &str,
        now_micros: i64,
        max_attempts: i64,
    ) -> Result<bool> {
        dispatch_mysql!(
            self,
            verify_and_consume_email_code,
            purpose,
            canonical_email,
            code_hash,
            now_micros,
            max_attempts
        );
        let conn = self.sqlite().lock().unwrap();
        let row: Option<(i64, String, i64, i64)> = conn
            .query_row(
                "SELECT id, code_hash, attempts, expires_at
                 FROM email_verification_codes
                 WHERE canonical_email = ?1 AND purpose = ?2 AND consumed = 0
                 ORDER BY id DESC LIMIT 1",
                params![canonical_email, purpose],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((id, stored_hash, attempts, expires_at)) = row else {
            return Ok(false);
        };
        if expires_at < now_micros || attempts >= max_attempts {
            return Ok(false);
        }
        if stored_hash == code_hash {
            conn.execute(
                "UPDATE email_verification_codes SET consumed = 1 WHERE id = ?1",
                params![id],
            )?;
            Ok(true)
        } else {
            conn.execute(
                "UPDATE email_verification_codes SET attempts = attempts + 1 WHERE id = ?1",
                params![id],
            )?;
            Ok(false)
        }
    }

    pub fn insert_web_passkey(
        &self,
        web_user_id: i64,
        credential_id: &str,
        public_key_cose: &str,
        alg: i32,
        sign_count: u32,
        label: &str,
        transports: &str,
        created_at: i64,
    ) -> Result<i64> {
        dispatch_mysql!(
            self,
            insert_web_passkey,
            web_user_id,
            credential_id,
            public_key_cose,
            alg,
            sign_count,
            label,
            transports,
            created_at
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO web_passkeys (web_user_id, credential_id, public_key_cose, alg, sign_count, label, transports, created_at, last_used_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)",
            params![
                web_user_id,
                credential_id,
                public_key_cose,
                alg,
                i64::from(sign_count),
                label,
                transports,
                created_at
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_web_passkeys_by_user(&self, web_user_id: i64) -> Result<Vec<WebPasskeyRow>> {
        dispatch_mysql!(self, list_web_passkeys_by_user, web_user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, web_user_id, credential_id, public_key_cose, alg, sign_count, label, transports, created_at, last_used_at
             FROM web_passkeys WHERE web_user_id = ?1 ORDER BY id DESC",
        )?;
        let rows = stmt.query_map(params![web_user_id], |r| {
            let sc: i64 = r.get(5)?;
            Ok(WebPasskeyRow {
                id: r.get(0)?,
                web_user_id: r.get(1)?,
                credential_id: r.get(2)?,
                public_key_cose: r.get(3)?,
                alg: r.get(4)?,
                sign_count: sc.max(0) as u32,
                label: r.get(6)?,
                transports: r.get(7)?,
                created_at: r.get(8)?,
                last_used_at: r.get(9)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_web_passkey_by_credential_id(
        &self,
        credential_id: &str,
    ) -> Result<Option<WebPasskeyRow>> {
        dispatch_mysql!(self, get_web_passkey_by_credential_id, credential_id);
        let conn = self.sqlite().lock().unwrap();
        let row = conn
            .query_row(
                "SELECT id, web_user_id, credential_id, public_key_cose, alg, sign_count, label, transports, created_at, last_used_at
                 FROM web_passkeys WHERE credential_id = ?1 LIMIT 1",
                params![credential_id],
                |r| {
                    let sc: i64 = r.get(5)?;
                    Ok(WebPasskeyRow {
                        id: r.get(0)?,
                        web_user_id: r.get(1)?,
                        credential_id: r.get(2)?,
                        public_key_cose: r.get(3)?,
                        alg: r.get(4)?,
                        sign_count: sc.max(0) as u32,
                        label: r.get(6)?,
                        transports: r.get(7)?,
                        created_at: r.get(8)?,
                        last_used_at: r.get(9)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn update_web_passkey_usage(
        &self,
        id: i64,
        sign_count: u32,
        last_used_at: i64,
    ) -> Result<()> {
        dispatch_mysql!(self, update_web_passkey_usage, id, sign_count, last_used_at);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "UPDATE web_passkeys SET sign_count = ?1, last_used_at = ?2 WHERE id = ?3",
            params![i64::from(sign_count), last_used_at, id],
        )?;
        Ok(())
    }

    pub fn delete_web_passkey(&self, id: i64, web_user_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_web_passkey, id, web_user_id);
        let conn = self.sqlite().lock().unwrap();
        let n = conn.execute(
            "DELETE FROM web_passkeys WHERE id = ?1 AND web_user_id = ?2",
            params![id, web_user_id],
        )?;
        Ok(n > 0)
    }

    pub fn list_web_users(&self) -> Result<Vec<WebUserRow>> {
        dispatch_mysql!(self, list_web_users);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT web_user_id, username, display_name, password_hash, disabled, active_game_user_id, created_at, updated_at, role, email, canonical_email, email_verified_at
             FROM web_users ORDER BY web_user_id ASC",
        )?;
        let rows = stmt.query_map([], Self::map_web_user_row)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn has_any_web_user(&self) -> Result<bool> {
        dispatch_mysql!(self, has_any_web_user);
        let conn = self.sqlite().lock().unwrap();
        let exists: Option<i64> = conn
            .query_row("SELECT 1 FROM web_users LIMIT 1", [], |r| r.get(0))
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn set_web_user_role(&self, web_user_id: i64, role: &str) -> Result<bool> {
        let normalized = match role.trim().to_ascii_lowercase().as_str() {
            "admin" => "admin",
            "player" => "player",
            other => anyhow::bail!("Invalid web user role '{other}'; expected 'admin' or 'player'"),
        };
        dispatch_mysql!(self, set_web_user_role, web_user_id, normalized);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE web_users SET role = ?1 WHERE web_user_id = ?2",
            params![normalized, web_user_id],
        )?;
        Ok(affected > 0)
    }

    pub fn update_web_user_profile(
        &self,
        web_user_id: i64,
        display_name: &str,
        now: i64,
    ) -> Result<bool> {
        dispatch_mysql!(self, update_web_user_profile, web_user_id, display_name, now);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE web_users SET display_name = ?1, updated_at = ?2 WHERE web_user_id = ?3",
            params![display_name, now, web_user_id],
        )?;
        Ok(affected > 0)
    }

    pub fn update_web_user_password(
        &self,
        web_user_id: i64,
        password_hash: &str,
        now: i64,
    ) -> Result<bool> {
        dispatch_mysql!(self, update_web_user_password, web_user_id, password_hash, now);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE web_users SET password_hash = ?1, updated_at = ?2 WHERE web_user_id = ?3",
            params![password_hash, now, web_user_id],
        )?;
        Ok(affected > 0)
    }

    pub fn set_web_user_disabled(
        &self,
        web_user_id: i64,
        disabled: bool,
        now: i64,
    ) -> Result<bool> {
        dispatch_mysql!(self, set_web_user_disabled, web_user_id, disabled, now);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE web_users SET disabled = ?1, updated_at = ?2 WHERE web_user_id = ?3",
            params![if disabled { 1 } else { 0 }, now, web_user_id],
        )?;
        Ok(affected > 0)
    }

    pub fn set_web_user_active_game(
        &self,
        web_user_id: i64,
        game_user_id: Option<i64>,
        now: i64,
    ) -> Result<bool> {
        dispatch_mysql!(self, set_web_user_active_game, web_user_id, game_user_id, now);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "UPDATE web_users SET active_game_user_id = ?1, updated_at = ?2 WHERE web_user_id = ?3",
            params![game_user_id, now, web_user_id],
        )?;
        Ok(affected > 0)
    }

    pub fn bind_web_user_game_account(
        &self,
        web_user_id: i64,
        game_user_id: i64,
        now: i64,
    ) -> Result<()> {
        dispatch_mysql!(self, bind_web_user_game_account, web_user_id, game_user_id, now);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let existing_for_web: Option<i64> = tx
            .query_row(
                "SELECT game_user_id FROM web_user_game_bindings WHERE web_user_id = ?1 LIMIT 1",
                params![web_user_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(existing_gid) = existing_for_web {
            if existing_gid == game_user_id {
                tx.execute(
                    "UPDATE web_users SET active_game_user_id = ?1, updated_at = ?2 WHERE web_user_id = ?3",
                    params![game_user_id, now, web_user_id],
                )?;
                tx.commit()?;
                return Ok(());
            }
            anyhow::bail!("each web user can only own one game account");
        }
        let existing_for_game: Option<i64> = tx
            .query_row(
                "SELECT web_user_id FROM web_user_game_bindings WHERE game_user_id = ?1 LIMIT 1",
                params![game_user_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(existing_wid) = existing_for_game {
            if existing_wid != web_user_id {
                anyhow::bail!("this game account is already bound to another web user");
            }
        }
        tx.execute(
            "INSERT INTO web_user_game_bindings (web_user_id, game_user_id, bound_at)
             VALUES (?1, ?2, ?3)",
            params![web_user_id, game_user_id, now],
        )?;
        tx.execute(
            "UPDATE web_users
             SET active_game_user_id = ?1, updated_at = ?2
             WHERE web_user_id = ?3",
            params![game_user_id, now, web_user_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn switch_web_user_active_game(
        &self,
        web_user_id: i64,
        game_user_id: i64,
        now: i64,
    ) -> Result<bool> {
        dispatch_mysql!(self, switch_web_user_active_game, web_user_id, game_user_id, now);
        let conn = self.sqlite().lock().unwrap();
        let bound: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM web_user_game_bindings WHERE web_user_id = ?1 AND game_user_id = ?2",
                params![web_user_id, game_user_id],
                |r| r.get(0),
            )
            .optional()?;
        if bound.is_none() {
            return Ok(false);
        }
        let affected = conn.execute(
            "UPDATE web_users SET active_game_user_id = ?1, updated_at = ?2 WHERE web_user_id = ?3",
            params![game_user_id, now, web_user_id],
        )?;
        Ok(affected > 0)
    }

    pub fn unbind_web_user_game_account(
        &self,
        web_user_id: i64,
        game_user_id: i64,
        now: i64,
    ) -> Result<bool> {
        dispatch_mysql!(self, unbind_web_user_game_account, web_user_id, game_user_id, now);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let affected = tx.execute(
            "DELETE FROM web_user_game_bindings WHERE web_user_id = ?1 AND game_user_id = ?2",
            params![web_user_id, game_user_id],
        )?;
        if affected > 0 {
            let current_active: Option<i64> = tx
                .query_row(
                    "SELECT active_game_user_id FROM web_users WHERE web_user_id = ?1",
                    params![web_user_id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            if current_active == Some(game_user_id) {
                let fallback: Option<i64> = tx
                    .query_row(
                        "SELECT game_user_id FROM web_user_game_bindings
                         WHERE web_user_id = ?1 ORDER BY bound_at ASC LIMIT 1",
                        params![web_user_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                tx.execute(
                    "UPDATE web_users SET active_game_user_id = ?1, updated_at = ?2 WHERE web_user_id = ?3",
                    params![fallback, now, web_user_id],
                )?;
            }
        }
        tx.commit()?;
        Ok(affected > 0)
    }

    pub fn list_web_user_bindings(&self, web_user_id: i64) -> Result<Vec<WebUserGameBindingRow>> {
        dispatch_mysql!(self, list_web_user_bindings, web_user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT web_user_id, game_user_id, bound_at
             FROM web_user_game_bindings
             WHERE web_user_id = ?1
             ORDER BY bound_at ASC",
        )?;
        let rows = stmt.query_map(params![web_user_id], |r| {
            Ok(WebUserGameBindingRow {
                web_user_id: r.get(0)?,
                game_user_id: r.get(1)?,
                bound_at: r.get(2)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_binding_owner(&self, game_user_id: i64) -> Result<Option<i64>> {
        dispatch_mysql!(self, get_binding_owner, game_user_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT web_user_id FROM web_user_game_bindings WHERE game_user_id = ?1",
                params![game_user_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    // ---- Announcements ----

    fn map_announcement_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AnnouncementRecord> {
        Ok(AnnouncementRecord {
            id: r.get(0)?,
            title: r.get(1)?,
            body: r.get(2)?,
            banner_path: r.get(3)?,
            notification_tab_category: r.get(4)?,
            notification_category: r.get(5)?,
            is_confirmation: r.get::<_, i64>(6)? != 0,
            sort_order: r.get(7)?,
            enabled: r.get::<_, i64>(8)? != 0,
            posting_at: r.get(9)?,
            last_updated_at: r.get(10)?,
            start_at: r.get(11)?,
            end_at: r.get(12)?,
            created_at: r.get(13)?,
            updated_at: r.get(14)?,
        })
    }

    pub fn upsert_announcement(&self, rec: &AnnouncementRecord) -> Result<i64> {
        dispatch_mysql!(self, upsert_announcement, rec);
        let conn = self.sqlite().lock().unwrap();
        if rec.id > 0 {
            let affected = conn.execute(
                "UPDATE announcements SET
                    title = ?1, body = ?2, banner_path = ?3,
                    notification_tab_category = ?4, notification_category = ?5,
                    is_confirmation = ?6, sort_order = ?7, enabled = ?8,
                    posting_at = ?9, last_updated_at = ?10,
                    start_at = ?11, end_at = ?12, updated_at = ?13
                 WHERE id = ?14",
                params![
                    rec.title,
                    rec.body,
                    rec.banner_path,
                    rec.notification_tab_category,
                    rec.notification_category,
                    if rec.is_confirmation { 1 } else { 0 },
                    rec.sort_order,
                    if rec.enabled { 1 } else { 0 },
                    rec.posting_at,
                    rec.last_updated_at,
                    rec.start_at,
                    rec.end_at,
                    rec.updated_at,
                    rec.id,
                ],
            )?;
            if affected > 0 {
                return Ok(rec.id);
            }
        }
        conn.execute(
            "INSERT INTO announcements (
                title, body, banner_path, notification_tab_category, notification_category,
                is_confirmation, sort_order, enabled, posting_at, last_updated_at,
                start_at, end_at, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                rec.title,
                rec.body,
                rec.banner_path,
                rec.notification_tab_category,
                rec.notification_category,
                if rec.is_confirmation { 1 } else { 0 },
                rec.sort_order,
                if rec.enabled { 1 } else { 0 },
                rec.posting_at,
                rec.last_updated_at,
                rec.start_at,
                rec.end_at,
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_announcements(&self, only_enabled: bool) -> Result<Vec<AnnouncementRecord>> {
        dispatch_mysql!(self, list_announcements, only_enabled);
        let conn = self.sqlite().lock().unwrap();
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
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], Self::map_announcement_row)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_announcement(&self, id: i64) -> Result<Option<AnnouncementRecord>> {
        dispatch_mysql!(self, get_announcement, id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT id, title, body, banner_path, notification_tab_category, notification_category,
                        is_confirmation, sort_order, enabled, posting_at, last_updated_at,
                        start_at, end_at, created_at, updated_at
                 FROM announcements WHERE id = ?1",
                params![id],
                Self::map_announcement_row,
            )
            .optional()?)
    }

    pub fn delete_announcement(&self, id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_announcement, id);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute("DELETE FROM announcements WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    // ---- Login Bonuses ----

    fn map_login_bonus_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<LoginBonusRecord> {
        Ok(LoginBonusRecord {
            login_bonus_id: r.get(0)?,
            title: r.get(1)?,
            bonus_type: r.get(2)?,
            layout_type: r.get(3)?,
            start_date: r.get(4)?,
            end_date: r.get(5)?,
            message_template: r.get(6)?,
            background_image_path: r.get(7)?,
            cardboard_image_path: r.get(8)?,
            logo_image_path: r.get(9)?,
            total_days: r.get(10)?,
            is_loop: r.get::<_, i64>(11)? != 0,
            sort_order: r.get(12)?,
            details_json: r.get(13)?,
            navigation_spine_id: r.get(14)?,
            voice_asset_id: r.get(15)?,
            send_to_inbox: r.get::<_, i64>(16)? != 0,
            enabled: r.get::<_, i64>(17)? != 0,
            created_at: r.get(18)?,
            updated_at: r.get(19)?,
        })
    }

    pub fn upsert_login_bonus(&self, rec: &LoginBonusRecord) -> Result<i64> {
        dispatch_mysql!(self, upsert_login_bonus, rec);
        let conn = self.sqlite().lock().unwrap();
        if rec.login_bonus_id > 0 {
            let affected = conn.execute(
                "UPDATE login_bonuses SET
                    title = ?1, bonus_type = ?2, layout_type = ?3, start_date = ?4, end_date = ?5,
                    message_template = ?6, background_image_path = ?7, cardboard_image_path = ?8,
                    logo_image_path = ?9, total_days = ?10, is_loop = ?11, sort_order = ?12,
                    details_json = ?13, navigation_spine_id = ?14, voice_asset_id = ?15,
                    send_to_inbox = ?16, enabled = ?17, updated_at = ?18
                 WHERE login_bonus_id = ?19",
                params![
                    rec.title,
                    rec.bonus_type,
                    rec.layout_type,
                    rec.start_date,
                    rec.end_date,
                    rec.message_template,
                    rec.background_image_path,
                    rec.cardboard_image_path,
                    rec.logo_image_path,
                    rec.total_days,
                    if rec.is_loop { 1 } else { 0 },
                    rec.sort_order,
                    rec.details_json,
                    rec.navigation_spine_id,
                    rec.voice_asset_id,
                    if rec.send_to_inbox { 1 } else { 0 },
                    if rec.enabled { 1 } else { 0 },
                    rec.updated_at,
                    rec.login_bonus_id,
                ],
            )?;
            if affected > 0 {
                return Ok(rec.login_bonus_id);
            }
        }
        conn.execute(
            "INSERT INTO login_bonuses (
                title, bonus_type, layout_type, start_date, end_date,
                message_template, background_image_path, cardboard_image_path,
                logo_image_path, total_days, is_loop, sort_order,
                details_json, navigation_spine_id, voice_asset_id,
                send_to_inbox, enabled, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
            params![
                rec.title,
                rec.bonus_type,
                rec.layout_type,
                rec.start_date,
                rec.end_date,
                rec.message_template,
                rec.background_image_path,
                rec.cardboard_image_path,
                rec.logo_image_path,
                rec.total_days,
                if rec.is_loop { 1 } else { 0 },
                rec.sort_order,
                rec.details_json,
                rec.navigation_spine_id,
                rec.voice_asset_id,
                if rec.send_to_inbox { 1 } else { 0 },
                if rec.enabled { 1 } else { 0 },
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_login_bonuses(&self, only_enabled: bool) -> Result<Vec<LoginBonusRecord>> {
        dispatch_mysql!(self, list_login_bonuses, only_enabled);
        let conn = self.sqlite().lock().unwrap();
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
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], Self::map_login_bonus_row)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_login_bonus(&self, login_bonus_id: i64) -> Result<Option<LoginBonusRecord>> {
        dispatch_mysql!(self, get_login_bonus, login_bonus_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT login_bonus_id, title, bonus_type, layout_type, start_date, end_date,
                        message_template, background_image_path, cardboard_image_path, logo_image_path,
                        total_days, is_loop, sort_order, details_json, navigation_spine_id, voice_asset_id,
                        send_to_inbox, enabled, created_at, updated_at
                 FROM login_bonuses WHERE login_bonus_id = ?1",
                params![login_bonus_id],
                Self::map_login_bonus_row,
            )
            .optional()?)
    }

    pub fn delete_login_bonus(&self, login_bonus_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_login_bonus, login_bonus_id);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let affected = tx.execute(
            "DELETE FROM login_bonuses WHERE login_bonus_id = ?1",
            params![login_bonus_id],
        )?;
        tx.execute(
            "DELETE FROM user_login_bonus_progress WHERE login_bonus_id = ?1",
            params![login_bonus_id],
        )?;
        tx.commit()?;
        Ok(affected > 0)
    }

    pub fn get_user_login_bonus_progress(
        &self,
        user_id: i64,
        login_bonus_id: i64,
    ) -> Result<Option<UserLoginBonusProgressRow>> {
        dispatch_mysql!(self, get_user_login_bonus_progress, user_id, login_bonus_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT user_id, login_bonus_id, current_login_count, last_claimed_reset_micros, updated_at
                 FROM user_login_bonus_progress
                 WHERE user_id = ?1 AND login_bonus_id = ?2",
                params![user_id, login_bonus_id],
                |r| {
                    Ok(UserLoginBonusProgressRow {
                        user_id: r.get(0)?,
                        login_bonus_id: r.get(1)?,
                        current_login_count: r.get(2)?,
                        last_claimed_reset_micros: r.get(3)?,
                        updated_at: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn upsert_user_login_bonus_progress(
        &self,
        prog: &UserLoginBonusProgressRow,
    ) -> Result<()> {
        dispatch_mysql!(self, upsert_user_login_bonus_progress, prog);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO user_login_bonus_progress (
                user_id, login_bonus_id, current_login_count, last_claimed_reset_micros, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(user_id, login_bonus_id) DO UPDATE SET
                current_login_count = excluded.current_login_count,
                last_claimed_reset_micros = excluded.last_claimed_reset_micros,
                updated_at = excluded.updated_at",
            params![
                prog.user_id,
                prog.login_bonus_id,
                prog.current_login_count,
                prog.last_claimed_reset_micros,
                prog.updated_at,
            ],
        )?;
        Ok(())
    }

    // ---- CDKeys ----

    fn map_cdkey_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CdkeyRecord> {
        Ok(CdkeyRecord {
            code: r.get(0)?,
            title: r.get(1)?,
            description: r.get(2)?,
            rewards_json: r.get(3)?,
            max_uses: r.get(4)?,
            used_count: r.get(5)?,
            per_user_limit: r.get(6)?,
            expires_at: r.get(7)?,
            enabled: r.get::<_, i64>(8)? != 0,
            created_at: r.get(9)?,
            updated_at: r.get(10)?,
        })
    }

    pub fn upsert_cdkey(&self, rec: &CdkeyRecord) -> Result<()> {
        dispatch_mysql!(self, upsert_cdkey, rec);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO cdkeys (
                code, title, description, rewards_json, max_uses, used_count,
                per_user_limit, expires_at, enabled, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(code) DO UPDATE SET
                title = excluded.title,
                description = excluded.description,
                rewards_json = excluded.rewards_json,
                max_uses = excluded.max_uses,
                per_user_limit = excluded.per_user_limit,
                expires_at = excluded.expires_at,
                enabled = excluded.enabled,
                updated_at = excluded.updated_at",
            params![
                rec.code,
                rec.title,
                rec.description,
                rec.rewards_json,
                rec.max_uses,
                rec.used_count,
                rec.per_user_limit,
                rec.expires_at,
                if rec.enabled { 1 } else { 0 },
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_cdkey(&self, code: &str) -> Result<Option<CdkeyRecord>> {
        dispatch_mysql!(self, get_cdkey, code);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT code, title, description, rewards_json, max_uses, used_count,
                        per_user_limit, expires_at, enabled, created_at, updated_at
                 FROM cdkeys WHERE code = ?1",
                params![code],
                Self::map_cdkey_row,
            )
            .optional()?)
    }

    pub fn list_cdkeys(&self) -> Result<Vec<CdkeyRecord>> {
        dispatch_mysql!(self, list_cdkeys);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT code, title, description, rewards_json, max_uses, used_count,
                    per_user_limit, expires_at, enabled, created_at, updated_at
             FROM cdkeys ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], Self::map_cdkey_row)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn delete_cdkey(&self, code: &str) -> Result<bool> {
        dispatch_mysql!(self, delete_cdkey, code);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let affected = tx.execute("DELETE FROM cdkeys WHERE code = ?1", params![code])?;
        tx.execute("DELETE FROM cdkey_redemptions WHERE code = ?1", params![code])?;
        tx.commit()?;
        Ok(affected > 0)
    }

    pub fn redeem_cdkey_atomic(&self, code: &str, user_id: i64, now: i64) -> Result<CdkeyRecord> {
        dispatch_mysql!(self, redeem_cdkey_atomic, code, user_id, now);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let rec: CdkeyRecord = tx
            .query_row(
                "SELECT code, title, description, rewards_json, max_uses, used_count,
                        per_user_limit, expires_at, enabled, created_at, updated_at
                 FROM cdkeys WHERE code = ?1",
                params![code],
                Self::map_cdkey_row,
            )
            .optional()?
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
        let user_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM cdkey_redemptions WHERE code = ?1 AND user_id = ?2",
            params![code, user_id],
            |r| r.get(0),
        )?;
        if rec.per_user_limit > 0 && user_count >= rec.per_user_limit {
            anyhow::bail!("CDKey already redeemed by this user");
        }
        tx.execute(
            "UPDATE cdkeys SET used_count = used_count + 1, updated_at = ?1 WHERE code = ?2",
            params![now, code],
        )?;
        tx.execute(
            "INSERT INTO cdkey_redemptions (code, user_id, redeemed_at) VALUES (?1, ?2, ?3)",
            params![code, user_id, now],
        )?;
        tx.commit()?;
        let mut updated = rec;
        updated.used_count += 1;
        updated.updated_at = now;
        Ok(updated)
    }

    pub fn list_cdkey_redemptions(&self, code: &str) -> Result<Vec<CdkeyRedemptionRecord>> {
        dispatch_mysql!(self, list_cdkey_redemptions, code);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, code, user_id, redeemed_at
             FROM cdkey_redemptions WHERE code = ?1 ORDER BY redeemed_at DESC",
        )?;
        let rows = stmt.query_map(params![code], |r| {
            Ok(CdkeyRedemptionRecord {
                id: r.get(0)?,
                code: r.get(1)?,
                user_id: r.get(2)?,
                redeemed_at: r.get(3)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    // ---- Web Shop Offers & Claims ----

    fn map_web_shop_offer_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<WebShopOfferRecord> {
        Ok(WebShopOfferRecord {
            offer_id: r.get(0)?,
            title: r.get(1)?,
            description: r.get(2)?,
            category: r.get(3)?,
            price_label: r.get(4)?,
            jewel_shop_item_master_id: r.get(5)?,
            rewards_json: r.get(6)?,
            max_claims_per_user: r.get(7)?,
            enabled: r.get::<_, i64>(8)? != 0,
            sort_order: r.get(9)?,
            created_at: r.get(10)?,
            updated_at: r.get(11)?,
        })
    }

    pub fn upsert_web_shop_offer(&self, rec: &WebShopOfferRecord) -> Result<i64> {
        dispatch_mysql!(self, upsert_web_shop_offer, rec);
        let conn = self.sqlite().lock().unwrap();
        if rec.offer_id > 0 {
            let affected = conn.execute(
                "UPDATE web_shop_offers SET
                    title = ?1, description = ?2, category = ?3, price_label = ?4,
                    jewel_shop_item_master_id = ?5, rewards_json = ?6, max_claims_per_user = ?7,
                    enabled = ?8, sort_order = ?9, updated_at = ?10
                 WHERE offer_id = ?11",
                params![
                    rec.title,
                    rec.description,
                    rec.category,
                    rec.price_label,
                    rec.jewel_shop_item_master_id,
                    rec.rewards_json,
                    rec.max_claims_per_user,
                    if rec.enabled { 1 } else { 0 },
                    rec.sort_order,
                    rec.updated_at,
                    rec.offer_id,
                ],
            )?;
            if affected > 0 {
                return Ok(rec.offer_id);
            }
        }
        conn.execute(
            "INSERT INTO web_shop_offers (
                title, description, category, price_label, jewel_shop_item_master_id,
                rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                rec.title,
                rec.description,
                rec.category,
                rec.price_label,
                rec.jewel_shop_item_master_id,
                rec.rewards_json,
                rec.max_claims_per_user,
                if rec.enabled { 1 } else { 0 },
                rec.sort_order,
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_web_shop_offers(&self, only_enabled: bool) -> Result<Vec<WebShopOfferRecord>> {
        dispatch_mysql!(self, list_web_shop_offers, only_enabled);
        let conn = self.sqlite().lock().unwrap();
        let sql = if only_enabled {
            "SELECT offer_id, title, description, category, price_label, jewel_shop_item_master_id,
                    rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
             FROM web_shop_offers WHERE enabled = 1 ORDER BY sort_order ASC, offer_id ASC"
        } else {
            "SELECT offer_id, title, description, category, price_label, jewel_shop_item_master_id,
                    rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
             FROM web_shop_offers ORDER BY sort_order ASC, offer_id ASC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], Self::map_web_shop_offer_row)?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_web_shop_offer(&self, offer_id: i64) -> Result<Option<WebShopOfferRecord>> {
        dispatch_mysql!(self, get_web_shop_offer, offer_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT offer_id, title, description, category, price_label, jewel_shop_item_master_id,
                        rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
                 FROM web_shop_offers WHERE offer_id = ?1",
                params![offer_id],
                Self::map_web_shop_offer_row,
            )
            .optional()?)
    }

    pub fn delete_web_shop_offer(&self, offer_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_web_shop_offer, offer_id);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let affected = tx.execute(
            "DELETE FROM web_shop_offers WHERE offer_id = ?1",
            params![offer_id],
        )?;
        tx.execute(
            "DELETE FROM web_shop_claims WHERE offer_id = ?1",
            params![offer_id],
        )?;
        tx.commit()?;
        Ok(affected > 0)
    }

    pub fn count_web_shop_claims(&self, offer_id: i64, user_id: i64) -> Result<i64> {
        dispatch_mysql!(self, count_web_shop_claims, offer_id, user_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn.query_row(
            "SELECT COUNT(*) FROM web_shop_claims WHERE offer_id = ?1 AND user_id = ?2",
            params![offer_id, user_id],
            |r| r.get(0),
        )?)
    }

    pub fn record_web_shop_claim_atomic(
        &self,
        offer_id: i64,
        user_id: i64,
        web_user_id: Option<i64>,
        now: i64,
    ) -> Result<WebShopOfferRecord> {
        dispatch_mysql!(
            self,
            record_web_shop_claim_atomic,
            offer_id,
            user_id,
            web_user_id,
            now
        );
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let offer = tx
            .query_row(
                "SELECT offer_id, title, description, category, price_label, jewel_shop_item_master_id,
                        rewards_json, max_claims_per_user, enabled, sort_order, created_at, updated_at
                 FROM web_shop_offers WHERE offer_id = ?1",
                params![offer_id],
                Self::map_web_shop_offer_row,
            )
            .optional()?
            .ok_or_else(|| anyhow::anyhow!("Offer not found"))?;
        if !offer.enabled {
            anyhow::bail!("Offer is disabled");
        }
        let cnt: i64 = tx.query_row(
            "SELECT COUNT(*) FROM web_shop_claims WHERE offer_id = ?1 AND user_id = ?2",
            params![offer_id, user_id],
            |r| r.get(0),
        )?;
        if offer.max_claims_per_user > 0 && cnt >= offer.max_claims_per_user {
            anyhow::bail!("Claim limit reached for this offer");
        }
        tx.execute(
            "INSERT INTO web_shop_claims (offer_id, user_id, web_user_id, claimed_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![offer_id, user_id, web_user_id, now],
        )?;
        tx.commit()?;
        Ok(offer)
    }

    pub fn list_web_shop_claims_for_user(&self, user_id: i64) -> Result<Vec<WebShopClaimRecord>> {
        dispatch_mysql!(self, list_web_shop_claims_for_user, user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, offer_id, user_id, web_user_id, claimed_at
             FROM web_shop_claims WHERE user_id = ?1 ORDER BY claimed_at DESC",
        )?;
        let rows = stmt.query_map(params![user_id], |r| {
            Ok(WebShopClaimRecord {
                id: r.get(0)?,
                offer_id: r.get(1)?,
                user_id: r.get(2)?,
                web_user_id: r.get(3)?,
                claimed_at: r.get(4)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    // ---- Gacha Histories & User State ----

    pub fn add_gacha_history(
        &self,
        user_id: i64,
        gacha_master_id: i64,
        draw_count: i64,
        results_json: &str,
        now: i64,
    ) -> Result<i64> {
        dispatch_mysql!(
            self,
            add_gacha_history,
            user_id,
            gacha_master_id,
            draw_count,
            results_json,
            now
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO gacha_histories (user_id, gacha_master_id, draw_count, results_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![user_id, gacha_master_id, draw_count, results_json, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_gacha_histories(
        &self,
        user_id: i64,
        limit: usize,
    ) -> Result<Vec<GachaHistoryRecord>> {
        dispatch_mysql!(self, list_gacha_histories, user_id, limit);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, user_id, gacha_master_id, draw_count, results_json, created_at
             FROM gacha_histories WHERE user_id = ?1
             ORDER BY created_at DESC, id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![user_id, limit as i64], |r| {
            Ok(GachaHistoryRecord {
                id: r.get(0)?,
                user_id: r.get(1)?,
                gacha_master_id: r.get(2)?,
                draw_count: r.get(3)?,
                results_json: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_gacha_user_state(
        &self,
        user_id: i64,
        gacha_master_id: i64,
    ) -> Result<Option<GachaUserStateRecord>> {
        dispatch_mysql!(self, get_gacha_user_state, user_id, gacha_master_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT user_id, gacha_master_id, total_draws, pity_count, exchange_points,
                        daily_free_used_at, reroll_results_json, selected_things_json, updated_at
                 FROM gacha_user_state
                 WHERE user_id = ?1 AND gacha_master_id = ?2",
                params![user_id, gacha_master_id],
                |r| {
                    Ok(GachaUserStateRecord {
                        user_id: r.get(0)?,
                        gacha_master_id: r.get(1)?,
                        total_draws: r.get(2)?,
                        pity_count: r.get(3)?,
                        exchange_points: r.get(4)?,
                        daily_free_used_at: r.get(5)?,
                        reroll_results_json: r.get(6)?,
                        selected_things_json: r.get(7)?,
                        updated_at: r.get(8)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn upsert_gacha_user_state(&self, st: &GachaUserStateRecord) -> Result<()> {
        dispatch_mysql!(self, upsert_gacha_user_state, st);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO gacha_user_state (
                user_id, gacha_master_id, total_draws, pity_count, exchange_points,
                daily_free_used_at, reroll_results_json, selected_things_json, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(user_id, gacha_master_id) DO UPDATE SET
                total_draws = excluded.total_draws,
                pity_count = excluded.pity_count,
                exchange_points = excluded.exchange_points,
                daily_free_used_at = excluded.daily_free_used_at,
                reroll_results_json = excluded.reroll_results_json,
                selected_things_json = excluded.selected_things_json,
                updated_at = excluded.updated_at",
            params![
                st.user_id,
                st.gacha_master_id,
                st.total_draws,
                st.pity_count,
                st.exchange_points,
                st.daily_free_used_at,
                st.reroll_results_json,
                st.selected_things_json,
                st.updated_at,
            ],
        )?;
        Ok(())
    }

    // ---- League Seasons & Scores ----

    pub fn upsert_league_season(&self, rec: &LeagueSeasonRecord) -> Result<i64> {
        dispatch_mysql!(self, upsert_league_season, rec);
        let conn = self.sqlite().lock().unwrap();
        if rec.season_id > 0 {
            let affected = conn.execute(
                "UPDATE league_seasons SET
                    title = ?1, start_date = ?2, end_date = ?3,
                    featured_music_ids_json = ?4, enabled = ?5, updated_at = ?6
                 WHERE season_id = ?7",
                params![
                    rec.title,
                    rec.start_date,
                    rec.end_date,
                    rec.featured_music_ids_json,
                    if rec.enabled { 1 } else { 0 },
                    rec.updated_at,
                    rec.season_id,
                ],
            )?;
            if affected > 0 {
                return Ok(rec.season_id);
            }
        }
        conn.execute(
            "INSERT INTO league_seasons (
                title, start_date, end_date, featured_music_ids_json, enabled, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                rec.title,
                rec.start_date,
                rec.end_date,
                rec.featured_music_ids_json,
                if rec.enabled { 1 } else { 0 },
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_league_seasons(&self) -> Result<Vec<LeagueSeasonRecord>> {
        dispatch_mysql!(self, list_league_seasons);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT season_id, title, start_date, end_date, featured_music_ids_json, enabled, created_at, updated_at
             FROM league_seasons ORDER BY season_id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(LeagueSeasonRecord {
                season_id: r.get(0)?,
                title: r.get(1)?,
                start_date: r.get(2)?,
                end_date: r.get(3)?,
                featured_music_ids_json: r.get(4)?,
                enabled: r.get::<_, i64>(5)? != 0,
                created_at: r.get(6)?,
                updated_at: r.get(7)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn upsert_league_score(&self, rec: &LeagueScoreRecord) -> Result<()> {
        dispatch_mysql!(self, upsert_league_score, rec);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO league_scores (
                season_id, user_id, music_master_id, score, league_class, party_json, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(season_id, user_id, music_master_id) DO UPDATE SET
                score = MAX(league_scores.score, excluded.score),
                league_class = excluded.league_class,
                party_json = CASE WHEN excluded.score >= league_scores.score THEN excluded.party_json ELSE league_scores.party_json END,
                updated_at = excluded.updated_at",
            params![
                rec.season_id,
                rec.user_id,
                rec.music_master_id,
                rec.score,
                rec.league_class,
                rec.party_json,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_league_scores_for_user(
        &self,
        season_id: i64,
        user_id: i64,
    ) -> Result<Vec<LeagueScoreRecord>> {
        dispatch_mysql!(self, list_league_scores_for_user, season_id, user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT season_id, user_id, music_master_id, score, league_class, party_json, updated_at
             FROM league_scores WHERE season_id = ?1 AND user_id = ?2 ORDER BY music_master_id ASC",
        )?;
        let rows = stmt.query_map(params![season_id, user_id], |r| {
            Ok(LeagueScoreRecord {
                season_id: r.get(0)?,
                user_id: r.get(1)?,
                music_master_id: r.get(2)?,
                score: r.get(3)?,
                league_class: r.get(4)?,
                party_json: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn list_league_leaderboard(
        &self,
        season_id: i64,
        limit: usize,
    ) -> Result<Vec<(i64, i64)>> {
        dispatch_mysql!(self, list_league_leaderboard, season_id, limit);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT user_id, SUM(score) AS total_score
             FROM league_scores WHERE season_id = ?1
             GROUP BY user_id ORDER BY total_score DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![season_id, limit as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    // ---- Audition Clear Parties ----

    pub fn upsert_audition_clear_party(
        &self,
        audition_master_id: i64,
        user_id: i64,
        score: i64,
        party_json: &str,
        now: i64,
    ) -> Result<()> {
        dispatch_mysql!(
            self,
            upsert_audition_clear_party,
            audition_master_id,
            user_id,
            score,
            party_json,
            now
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO audition_clear_parties (
                audition_master_id, user_id, score, party_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(audition_master_id, user_id) DO UPDATE SET
                score = MAX(audition_clear_parties.score, excluded.score),
                party_json = CASE WHEN excluded.score >= audition_clear_parties.score THEN excluded.party_json ELSE audition_clear_parties.party_json END,
                updated_at = excluded.updated_at",
            params![audition_master_id, user_id, score, party_json, now],
        )?;
        Ok(())
    }

    pub fn list_audition_clear_parties(
        &self,
        audition_master_id: i64,
        limit: usize,
    ) -> Result<Vec<AuditionClearPartyRecord>> {
        dispatch_mysql!(self, list_audition_clear_parties, audition_master_id, limit);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, audition_master_id, user_id, score, party_json, created_at, updated_at
             FROM audition_clear_parties
             WHERE audition_master_id = ?1
             ORDER BY score DESC, updated_at ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![audition_master_id, limit as i64], |r| {
            Ok(AuditionClearPartyRecord {
                id: r.get(0)?,
                audition_master_id: r.get(1)?,
                user_id: r.get(2)?,
                score: r.get(3)?,
                party_json: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    // ---- Masterdata Patches ----

    pub fn upsert_masterdata_patch(
        &self,
        table_name: &str,
        row_id: i64,
        patch_json: &str,
        now: i64,
    ) -> Result<()> {
        dispatch_mysql!(self, upsert_masterdata_patch, table_name, row_id, patch_json, now);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO masterdata_patches (table_name, row_id, patch_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(table_name, row_id) DO UPDATE SET
                patch_json = excluded.patch_json,
                updated_at = excluded.updated_at",
            params![table_name, row_id, patch_json, now],
        )?;
        Ok(())
    }

    pub fn list_masterdata_patches(
        &self,
        table_name: Option<&str>,
    ) -> Result<Vec<MasterdataPatchRecord>> {
        dispatch_mysql!(self, list_masterdata_patches, table_name);
        let conn = self.sqlite().lock().unwrap();
        let mut out = Vec::new();
        if let Some(tbl) = table_name {
            let mut stmt = conn.prepare(
                "SELECT table_name, row_id, patch_json, updated_at
                 FROM masterdata_patches WHERE table_name = ?1 ORDER BY row_id ASC",
            )?;
            let rows = stmt.query_map(params![tbl], |r| {
                Ok(MasterdataPatchRecord {
                    table_name: r.get(0)?,
                    row_id: r.get(1)?,
                    patch_json: r.get(2)?,
                    updated_at: r.get(3)?,
                })
            })?;
            out.extend(rows.filter_map(Result::ok));
        } else {
            let mut stmt = conn.prepare(
                "SELECT table_name, row_id, patch_json, updated_at
                 FROM masterdata_patches ORDER BY table_name ASC, row_id ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(MasterdataPatchRecord {
                    table_name: r.get(0)?,
                    row_id: r.get(1)?,
                    patch_json: r.get(2)?,
                    updated_at: r.get(3)?,
                })
            })?;
            out.extend(rows.filter_map(Result::ok));
        }
        Ok(out)
    }

    pub fn delete_masterdata_patch(&self, table_name: &str, row_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_masterdata_patch, table_name, row_id);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "DELETE FROM masterdata_patches WHERE table_name = ?1 AND row_id = ?2",
            params![table_name, row_id],
        )?;
        Ok(affected > 0)
    }

    // ---- Circle Chats, Read State, Logs, Invites & Requests ----

    pub fn add_circle_chat(
        &self,
        circle_id: &str,
        user_id: i64,
        chat_type: i64,
        message: &str,
        stamp_master_id: i64,
        now: i64,
    ) -> Result<i64> {
        dispatch_mysql!(
            self,
            add_circle_chat,
            circle_id,
            user_id,
            chat_type,
            message,
            stamp_master_id,
            now
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO circle_chats (circle_id, user_id, chat_type, message, stamp_master_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![circle_id, user_id, chat_type, message, stamp_master_id, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_circle_chats(
        &self,
        circle_id: &str,
        limit: usize,
    ) -> Result<Vec<CircleChatRecord>> {
        dispatch_mysql!(self, list_circle_chats, circle_id, limit);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT chat_id, circle_id, user_id, chat_type, message, stamp_master_id, created_at
             FROM circle_chats WHERE circle_id = ?1 ORDER BY chat_id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![circle_id, limit as i64], |r| {
            Ok(CircleChatRecord {
                chat_id: r.get(0)?,
                circle_id: r.get(1)?,
                user_id: r.get(2)?,
                chat_type: r.get(3)?,
                message: r.get(4)?,
                stamp_master_id: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn delete_circle_chat(&self, circle_id: &str, chat_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_circle_chat, circle_id, chat_id);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "DELETE FROM circle_chats WHERE circle_id = ?1 AND chat_id = ?2",
            params![circle_id, chat_id],
        )?;
        Ok(affected > 0)
    }

    pub fn upsert_circle_read_state(
        &self,
        circle_id: &str,
        user_id: i64,
        last_read_chat_id: i64,
        now: i64,
    ) -> Result<()> {
        dispatch_mysql!(
            self,
            upsert_circle_read_state,
            circle_id,
            user_id,
            last_read_chat_id,
            now
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO circle_read_state (circle_id, user_id, last_read_chat_id, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(circle_id, user_id) DO UPDATE SET
                last_read_chat_id = MAX(circle_read_state.last_read_chat_id, excluded.last_read_chat_id),
                updated_at = excluded.updated_at",
            params![circle_id, user_id, last_read_chat_id, now],
        )?;
        Ok(())
    }

    pub fn list_circle_read_states(&self, circle_id: &str) -> Result<Vec<CircleReadStateRecord>> {
        dispatch_mysql!(self, list_circle_read_states, circle_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT circle_id, user_id, last_read_chat_id, updated_at
             FROM circle_read_state WHERE circle_id = ?1",
        )?;
        let rows = stmt.query_map(params![circle_id], |r| {
            Ok(CircleReadStateRecord {
                circle_id: r.get(0)?,
                user_id: r.get(1)?,
                last_read_chat_id: r.get(2)?,
                updated_at: r.get(3)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn add_circle_activity_log(
        &self,
        circle_id: &str,
        user_id: i64,
        activity_type: i64,
        payload_json: &str,
        now: i64,
    ) -> Result<i64> {
        dispatch_mysql!(
            self,
            add_circle_activity_log,
            circle_id,
            user_id,
            activity_type,
            payload_json,
            now
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO circle_activity_logs (circle_id, user_id, activity_type, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![circle_id, user_id, activity_type, payload_json, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_circle_activity_logs(
        &self,
        circle_id: &str,
        limit: usize,
    ) -> Result<Vec<CircleActivityLogRecord>> {
        dispatch_mysql!(self, list_circle_activity_logs, circle_id, limit);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT log_id, circle_id, user_id, activity_type, payload_json, created_at
             FROM circle_activity_logs WHERE circle_id = ?1 ORDER BY log_id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![circle_id, limit as i64], |r| {
            Ok(CircleActivityLogRecord {
                log_id: r.get(0)?,
                circle_id: r.get(1)?,
                user_id: r.get(2)?,
                activity_type: r.get(3)?,
                payload_json: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn upsert_circle_invite(
        &self,
        circle_id: &str,
        target_user_id: i64,
        inviter_user_id: i64,
        now: i64,
    ) -> Result<()> {
        dispatch_mysql!(
            self,
            upsert_circle_invite,
            circle_id,
            target_user_id,
            inviter_user_id,
            now
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO circle_invites (circle_id, target_user_id, inviter_user_id, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(circle_id, target_user_id) DO UPDATE SET
                inviter_user_id = excluded.inviter_user_id,
                created_at = excluded.created_at",
            params![circle_id, target_user_id, inviter_user_id, now],
        )?;
        Ok(())
    }

    pub fn list_circle_invites_for_user(
        &self,
        target_user_id: i64,
    ) -> Result<Vec<CircleInviteRecord>> {
        dispatch_mysql!(self, list_circle_invites_for_user, target_user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT circle_id, target_user_id, inviter_user_id, created_at
             FROM circle_invites WHERE target_user_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![target_user_id], |r| {
            Ok(CircleInviteRecord {
                circle_id: r.get(0)?,
                target_user_id: r.get(1)?,
                inviter_user_id: r.get(2)?,
                created_at: r.get(3)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn delete_circle_invite(&self, circle_id: &str, target_user_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_circle_invite, circle_id, target_user_id);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "DELETE FROM circle_invites WHERE circle_id = ?1 AND target_user_id = ?2",
            params![circle_id, target_user_id],
        )?;
        Ok(affected > 0)
    }

    pub fn upsert_circle_request(
        &self,
        circle_id: &str,
        user_id: i64,
        now: i64,
    ) -> Result<()> {
        dispatch_mysql!(self, upsert_circle_request, circle_id, user_id, now);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO circle_requests (circle_id, user_id, created_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(circle_id, user_id) DO UPDATE SET created_at = excluded.created_at",
            params![circle_id, user_id, now],
        )?;
        Ok(())
    }

    pub fn list_circle_requests(&self, circle_id: &str) -> Result<Vec<CircleRequestRecord>> {
        dispatch_mysql!(self, list_circle_requests, circle_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT circle_id, user_id, created_at
             FROM circle_requests WHERE circle_id = ?1 ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![circle_id], |r| {
            Ok(CircleRequestRecord {
                circle_id: r.get(0)?,
                user_id: r.get(1)?,
                created_at: r.get(2)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn delete_circle_request(&self, circle_id: &str, user_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_circle_request, circle_id, user_id);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "DELETE FROM circle_requests WHERE circle_id = ?1 AND user_id = ?2",
            params![circle_id, user_id],
        )?;
        Ok(affected > 0)
    }

    // ---- Multi Rooms & Members ----

    pub fn upsert_multi_room(&self, rec: &MultiRoomRecord) -> Result<()> {
        dispatch_mysql!(self, upsert_multi_room, rec);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO multi_rooms (
                room_id, key_code, hall_type, live_setting_master_id, host_user_id,
                status, is_public, selected_music_id, data_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(room_id) DO UPDATE SET
                key_code = excluded.key_code,
                hall_type = excluded.hall_type,
                live_setting_master_id = excluded.live_setting_master_id,
                host_user_id = excluded.host_user_id,
                status = excluded.status,
                is_public = excluded.is_public,
                selected_music_id = excluded.selected_music_id,
                data_json = excluded.data_json,
                updated_at = excluded.updated_at",
            params![
                rec.room_id,
                rec.key_code,
                rec.hall_type,
                rec.live_setting_master_id,
                rec.host_user_id,
                rec.status,
                if rec.is_public { 1 } else { 0 },
                rec.selected_music_id,
                rec.data_json,
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_multi_rooms(&self, only_public: bool) -> Result<Vec<MultiRoomRecord>> {
        dispatch_mysql!(self, list_multi_rooms, only_public);
        let conn = self.sqlite().lock().unwrap();
        let sql = if only_public {
            "SELECT room_id, key_code, hall_type, live_setting_master_id, host_user_id,
                    status, is_public, selected_music_id, data_json, created_at, updated_at
             FROM multi_rooms WHERE is_public = 1 ORDER BY updated_at DESC"
        } else {
            "SELECT room_id, key_code, hall_type, live_setting_master_id, host_user_id,
                    status, is_public, selected_music_id, data_json, created_at, updated_at
             FROM multi_rooms ORDER BY updated_at DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| {
            Ok(MultiRoomRecord {
                room_id: r.get(0)?,
                key_code: r.get(1)?,
                hall_type: r.get(2)?,
                live_setting_master_id: r.get(3)?,
                host_user_id: r.get(4)?,
                status: r.get(5)?,
                is_public: r.get::<_, i64>(6)? != 0,
                selected_music_id: r.get(7)?,
                data_json: r.get(8)?,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn delete_multi_room(&self, room_id: &str) -> Result<bool> {
        dispatch_mysql!(self, delete_multi_room, room_id);
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let affected = tx.execute(
            "DELETE FROM multi_rooms WHERE room_id = ?1",
            params![room_id],
        )?;
        tx.execute(
            "DELETE FROM multi_room_members WHERE room_id = ?1",
            params![room_id],
        )?;
        tx.commit()?;
        Ok(affected > 0)
    }

    pub fn upsert_multi_room_member(&self, rec: &MultiRoomMemberRecord) -> Result<()> {
        dispatch_mysql!(self, upsert_multi_room_member, rec);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO multi_room_members (
                room_id, user_id, member_id, is_ready, difficulty, data_json, joined_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(room_id, user_id) DO UPDATE SET
                member_id = excluded.member_id,
                is_ready = excluded.is_ready,
                difficulty = excluded.difficulty,
                data_json = excluded.data_json",
            params![
                rec.room_id,
                rec.user_id,
                rec.member_id,
                if rec.is_ready { 1 } else { 0 },
                rec.difficulty,
                rec.data_json,
                rec.joined_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_multi_room_members(&self, room_id: &str) -> Result<Vec<MultiRoomMemberRecord>> {
        dispatch_mysql!(self, list_multi_room_members, room_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT room_id, user_id, member_id, is_ready, difficulty, data_json, joined_at
             FROM multi_room_members WHERE room_id = ?1 ORDER BY member_id ASC, joined_at ASC",
        )?;
        let rows = stmt.query_map(params![room_id], |r| {
            Ok(MultiRoomMemberRecord {
                room_id: r.get(0)?,
                user_id: r.get(1)?,
                member_id: r.get(2)?,
                is_ready: r.get::<_, i64>(3)? != 0,
                difficulty: r.get(4)?,
                data_json: r.get(5)?,
                joined_at: r.get(6)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn remove_multi_room_member(&self, room_id: &str, user_id: i64) -> Result<bool> {
        dispatch_mysql!(self, remove_multi_room_member, room_id, user_id);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "DELETE FROM multi_room_members WHERE room_id = ?1 AND user_id = ?2",
            params![room_id, user_id],
        )?;
        Ok(affected > 0)
    }

    // ---- User Photos & Albums ----

    pub fn upsert_user_photo(&self, rec: &UserPhotoRecord) -> Result<i64> {
        dispatch_mysql!(self, upsert_user_photo, rec);
        let conn = self.sqlite().lock().unwrap();
        if rec.photo_id > 0 {
            let affected = conn.execute(
                "UPDATE user_photos SET title = ?1, file_path = ?2, meta_json = ?3, updated_at = ?4
                 WHERE photo_id = ?5 AND user_id = ?6",
                params![
                    rec.title,
                    rec.file_path,
                    rec.meta_json,
                    rec.updated_at,
                    rec.photo_id,
                    rec.user_id,
                ],
            )?;
            if affected > 0 {
                return Ok(rec.photo_id);
            }
        }
        conn.execute(
            "INSERT INTO user_photos (user_id, title, file_path, meta_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                rec.user_id,
                rec.title,
                rec.file_path,
                rec.meta_json,
                rec.created_at,
                rec.updated_at,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_user_photos(&self, user_id: i64) -> Result<Vec<UserPhotoRecord>> {
        dispatch_mysql!(self, list_user_photos, user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT photo_id, user_id, title, file_path, meta_json, created_at, updated_at
             FROM user_photos WHERE user_id = ?1 ORDER BY photo_id DESC",
        )?;
        let rows = stmt.query_map(params![user_id], |r| {
            Ok(UserPhotoRecord {
                photo_id: r.get(0)?,
                user_id: r.get(1)?,
                title: r.get(2)?,
                file_path: r.get(3)?,
                meta_json: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn get_user_photo(&self, photo_id: i64) -> Result<Option<UserPhotoRecord>> {
        dispatch_mysql!(self, get_user_photo, photo_id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT photo_id, user_id, title, file_path, meta_json, created_at, updated_at
                 FROM user_photos WHERE photo_id = ?1",
                params![photo_id],
                |r| {
                    Ok(UserPhotoRecord {
                        photo_id: r.get(0)?,
                        user_id: r.get(1)?,
                        title: r.get(2)?,
                        file_path: r.get(3)?,
                        meta_json: r.get(4)?,
                        created_at: r.get(5)?,
                        updated_at: r.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn delete_user_photo(&self, user_id: i64, photo_id: i64) -> Result<bool> {
        dispatch_mysql!(self, delete_user_photo, user_id, photo_id);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "DELETE FROM user_photos WHERE photo_id = ?1 AND user_id = ?2",
            params![photo_id, user_id],
        )?;
        Ok(affected > 0)
    }

    pub fn upsert_user_album(&self, rec: &UserAlbumRecord) -> Result<()> {
        dispatch_mysql!(self, upsert_user_album, rec);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO user_albums (user_id, slot_index, photo_id, is_public, data_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(user_id, slot_index) DO UPDATE SET
                photo_id = excluded.photo_id,
                is_public = excluded.is_public,
                data_json = excluded.data_json,
                updated_at = excluded.updated_at",
            params![
                rec.user_id,
                rec.slot_index,
                rec.photo_id,
                if rec.is_public { 1 } else { 0 },
                rec.data_json,
                rec.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_user_albums(&self, user_id: i64) -> Result<Vec<UserAlbumRecord>> {
        dispatch_mysql!(self, list_user_albums, user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT album_id, user_id, slot_index, photo_id, is_public, data_json, updated_at
             FROM user_albums WHERE user_id = ?1 ORDER BY slot_index ASC",
        )?;
        let rows = stmt.query_map(params![user_id], |r| {
            Ok(UserAlbumRecord {
                album_id: r.get(0)?,
                user_id: r.get(1)?,
                slot_index: r.get(2)?,
                photo_id: r.get(3)?,
                is_public: r.get::<_, i64>(4)? != 0,
                data_json: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    // ---- Developer Applications & API Keys ----

    fn map_developer_application_row(
        r: &rusqlite::Row<'_>,
    ) -> rusqlite::Result<DeveloperApplicationRecord> {
        Ok(DeveloperApplicationRecord {
            id: r.get(0)?,
            web_user_id: r.get(1)?,
            app_name: r.get(2)?,
            description: r.get(3)?,
            contact: r.get(4)?,
            requested_scopes: r.get(5)?,
            status: r.get(6)?,
            review_note: r.get(7)?,
            rate_limit_per_min: r.get(8)?,
            created_at: r.get(9)?,
            reviewed_at: r.get(10)?,
        })
    }

    fn map_developer_api_key_row(
        r: &rusqlite::Row<'_>,
    ) -> rusqlite::Result<DeveloperApiKeyRecord> {
        Ok(DeveloperApiKeyRecord {
            key_id: r.get(0)?,
            web_user_id: r.get(1)?,
            app_id: r.get(2)?,
            name: r.get(3)?,
            key_prefix: r.get(4)?,
            key_hash: r.get(5)?,
            scopes: r.get(6)?,
            enabled: r.get::<_, i64>(7)? != 0,
            rate_limit_per_min: r.get(8)?,
            request_count: r.get(9)?,
            last_used_at: r.get(10)?,
            created_at: r.get(11)?,
        })
    }

    pub fn create_developer_application(
        &self,
        web_user_id: i64,
        app_name: &str,
        description: &str,
        contact: &str,
        requested_scopes: &str,
        now: i64,
    ) -> Result<DeveloperApplicationRecord> {
        dispatch_mysql!(
            self,
            create_developer_application,
            web_user_id,
            app_name,
            description,
            contact,
            requested_scopes,
            now
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO developer_applications (
                web_user_id, app_name, description, contact, requested_scopes,
                status, review_note, rate_limit_per_min, created_at, reviewed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, 'pending', '', 60, ?6, 0)",
            params![web_user_id, app_name, description, contact, requested_scopes, now],
        )?;
        let id = conn.last_insert_rowid();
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
        &self,
        web_user_id: Option<i64>,
    ) -> Result<Vec<DeveloperApplicationRecord>> {
        dispatch_mysql!(self, list_developer_applications, web_user_id);
        let conn = self.sqlite().lock().unwrap();
        if let Some(wid) = web_user_id {
            let mut stmt = conn.prepare(
                "SELECT id, web_user_id, app_name, description, contact, requested_scopes,
                        status, review_note, rate_limit_per_min, created_at, reviewed_at
                 FROM developer_applications WHERE web_user_id = ?1 ORDER BY id DESC",
            )?;
            let rows = stmt.query_map(params![wid], Self::map_developer_application_row)?;
            Ok(rows.filter_map(Result::ok).collect())
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, web_user_id, app_name, description, contact, requested_scopes,
                        status, review_note, rate_limit_per_min, created_at, reviewed_at
                 FROM developer_applications ORDER BY id DESC",
            )?;
            let rows = stmt.query_map([], Self::map_developer_application_row)?;
            Ok(rows.filter_map(Result::ok).collect())
        }
    }

    pub fn get_developer_application(&self, id: i64) -> Result<Option<DeveloperApplicationRecord>> {
        dispatch_mysql!(self, get_developer_application, id);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT id, web_user_id, app_name, description, contact, requested_scopes,
                        status, review_note, rate_limit_per_min, created_at, reviewed_at
                 FROM developer_applications WHERE id = ?1",
                params![id],
                Self::map_developer_application_row,
            )
            .optional()?)
    }

    pub fn review_developer_application(
        &self,
        id: i64,
        status: &str,
        review_note: &str,
        scopes: Option<&str>,
        rate_limit_per_min: Option<i64>,
        reviewed_at: i64,
    ) -> Result<bool> {
        dispatch_mysql!(
            self,
            review_developer_application,
            id,
            status,
            review_note,
            scopes,
            rate_limit_per_min,
            reviewed_at
        );
        let mut conn = self.sqlite().lock().unwrap();
        let tx = conn.transaction()?;
        let affected = tx.execute(
            "UPDATE developer_applications
             SET status = ?1,
                 review_note = ?2,
                 requested_scopes = COALESCE(?3, requested_scopes),
                 rate_limit_per_min = COALESCE(?4, rate_limit_per_min),
                 reviewed_at = ?5
             WHERE id = ?6",
            params![status, review_note, scopes, rate_limit_per_min, reviewed_at, id],
        )?;
        if affected > 0 && status == "revoked" {
            tx.execute(
                "UPDATE developer_api_keys SET enabled = 0 WHERE app_id = ?1",
                params![id],
            )?;
        }
        tx.commit()?;
        Ok(affected > 0)
    }

    pub fn create_developer_api_key(
        &self,
        web_user_id: i64,
        app_id: i64,
        name: &str,
        key_prefix: &str,
        key_hash: &str,
        scopes: &str,
        rate_limit_per_min: i64,
        now: i64,
    ) -> Result<DeveloperApiKeyRecord> {
        dispatch_mysql!(
            self,
            create_developer_api_key,
            web_user_id,
            app_id,
            name,
            key_prefix,
            key_hash,
            scopes,
            rate_limit_per_min,
            now
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO developer_api_keys (
                web_user_id, app_id, name, key_prefix, key_hash, scopes,
                enabled, rate_limit_per_min, request_count, last_used_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, 0, 0, ?8)",
            params![
                web_user_id,
                app_id,
                name,
                key_prefix,
                key_hash,
                scopes,
                rate_limit_per_min,
                now,
            ],
        )?;
        let key_id = conn.last_insert_rowid();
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
        &self,
        web_user_id: Option<i64>,
    ) -> Result<Vec<DeveloperApiKeyRecord>> {
        dispatch_mysql!(self, list_developer_api_keys, web_user_id);
        let conn = self.sqlite().lock().unwrap();
        if let Some(wid) = web_user_id {
            let mut stmt = conn.prepare(
                "SELECT key_id, web_user_id, app_id, name, key_prefix, key_hash, scopes,
                        enabled, rate_limit_per_min, request_count, last_used_at, created_at
                 FROM developer_api_keys WHERE web_user_id = ?1 ORDER BY key_id DESC",
            )?;
            let rows = stmt.query_map(params![wid], Self::map_developer_api_key_row)?;
            Ok(rows.filter_map(Result::ok).collect())
        } else {
            let mut stmt = conn.prepare(
                "SELECT key_id, web_user_id, app_id, name, key_prefix, key_hash, scopes,
                        enabled, rate_limit_per_min, request_count, last_used_at, created_at
                 FROM developer_api_keys ORDER BY key_id DESC",
            )?;
            let rows = stmt.query_map([], Self::map_developer_api_key_row)?;
            Ok(rows.filter_map(Result::ok).collect())
        }
    }

    pub fn find_developer_api_key_by_hash(
        &self,
        key_hash: &str,
    ) -> Result<Option<DeveloperApiKeyRecord>> {
        dispatch_mysql!(self, find_developer_api_key_by_hash, key_hash);
        let conn = self.sqlite().lock().unwrap();
        Ok(conn
            .query_row(
                "SELECT key_id, web_user_id, app_id, name, key_prefix, key_hash, scopes,
                        enabled, rate_limit_per_min, request_count, last_used_at, created_at
                 FROM developer_api_keys WHERE key_hash = ?1",
                params![key_hash],
                Self::map_developer_api_key_row,
            )
            .optional()?)
    }

    pub fn touch_developer_api_key_usage(&self, key_id: i64, now: i64) -> Result<()> {
        dispatch_mysql!(self, touch_developer_api_key_usage, key_id, now);
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "UPDATE developer_api_keys
             SET request_count = request_count + 1, last_used_at = ?1
             WHERE key_id = ?2",
            params![now, key_id],
        )?;
        Ok(())
    }

    pub fn revoke_developer_api_key(
        &self,
        key_id: i64,
        web_user_id_filter: Option<i64>,
    ) -> Result<bool> {
        dispatch_mysql!(self, revoke_developer_api_key, key_id, web_user_id_filter);
        let conn = self.sqlite().lock().unwrap();
        let affected = if let Some(wid) = web_user_id_filter {
            conn.execute(
                "UPDATE developer_api_keys SET enabled = 0 WHERE key_id = ?1 AND web_user_id = ?2",
                params![key_id, wid],
            )?
        } else {
            conn.execute(
                "UPDATE developer_api_keys SET enabled = 0 WHERE key_id = ?1",
                params![key_id],
            )?
        };
        Ok(affected > 0)
    }

    // ---- Targeted Per-Account Custom Chart Pushes ----

    pub fn push_custom_chart_to_user(
        &self,
        game_user_id: i64,
        chart_id: i64,
        web_user_id: i64,
        pushed_at: i64,
    ) -> Result<()> {
        dispatch_mysql!(
            self,
            push_custom_chart_to_user,
            game_user_id,
            chart_id,
            web_user_id,
            pushed_at
        );
        let conn = self.sqlite().lock().unwrap();
        conn.execute(
            "INSERT INTO user_custom_chart_pushes (game_user_id, chart_id, pushed_by_web_user_id, pushed_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(game_user_id, chart_id) DO UPDATE SET
                pushed_by_web_user_id = excluded.pushed_by_web_user_id,
                pushed_at = excluded.pushed_at",
            params![game_user_id, chart_id, web_user_id, pushed_at],
        )?;
        Ok(())
    }

    pub fn unpush_custom_chart_from_user(&self, game_user_id: i64, chart_id: i64) -> Result<bool> {
        dispatch_mysql!(self, unpush_custom_chart_from_user, game_user_id, chart_id);
        let conn = self.sqlite().lock().unwrap();
        let affected = conn.execute(
            "DELETE FROM user_custom_chart_pushes WHERE game_user_id = ?1 AND chart_id = ?2",
            params![game_user_id, chart_id],
        )?;
        Ok(affected > 0)
    }

    pub fn list_pushed_charts_for_user(
        &self,
        game_user_id: i64,
    ) -> Result<Vec<UserCustomChartPushRecord>> {
        dispatch_mysql!(self, list_pushed_charts_for_user, game_user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT game_user_id, chart_id, pushed_by_web_user_id, pushed_at
             FROM user_custom_chart_pushes
             WHERE game_user_id = ?1
             ORDER BY pushed_at DESC",
        )?;
        let rows = stmt.query_map(params![game_user_id], |r| {
            Ok(UserCustomChartPushRecord {
                game_user_id: r.get(0)?,
                chart_id: r.get(1)?,
                pushed_by_web_user_id: r.get(2)?,
                pushed_at: r.get(3)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn list_pushed_charts_for_web_user(
        &self,
        web_user_id: i64,
    ) -> Result<Vec<UserCustomChartPushRecord>> {
        dispatch_mysql!(self, list_pushed_charts_for_web_user, web_user_id);
        let conn = self.sqlite().lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT game_user_id, chart_id, pushed_by_web_user_id, pushed_at
             FROM user_custom_chart_pushes
             WHERE pushed_by_web_user_id = ?1
             ORDER BY pushed_at DESC",
        )?;
        let rows = stmt.query_map(params![web_user_id], |r| {
            Ok(UserCustomChartPushRecord {
                game_user_id: r.get(0)?,
                chart_id: r.get(1)?,
                pushed_by_web_user_id: r.get(2)?,
                pushed_at: r.get(3)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_one_to_one_web_game_bindings() {
        let dir = std::env::temp_dir().join(format!("sod_db_1to1_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("test.db")).unwrap();

        let w1 = db.create_web_user("u1", "U1", "h1", 100).unwrap();
        let w2 = db.create_web_user("u2", "U2", "h2", 100).unwrap();

        // 1:1 allowed
        db.bind_web_user_game_account(w1, 1001, 100).unwrap();
        // 1:N blocked
        assert!(db.bind_web_user_game_account(w1, 1002, 101).is_err());
        // N:1 blocked
        assert!(db.bind_web_user_game_account(w2, 1001, 102).is_err());

        // After unbinding w1 <-> 1001, swapping works 1:1
        assert!(db.unbind_web_user_game_account(w1, 1001, 103).unwrap());
        db.bind_web_user_game_account(w1, 1002, 104).unwrap();
        db.bind_web_user_game_account(w2, 1001, 105).unwrap();

        assert_eq!(db.get_binding_owner(1002).unwrap(), Some(w1));
        assert_eq!(db.get_binding_owner(1001).unwrap(), Some(w2));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn email_verification_code_lifecycle_and_lockout() {
        let dir = std::env::temp_dir().join(format!("sod_db_email_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("test.db")).unwrap();

        let w1 = db.create_web_user("u1", "U1", "h1", 100).unwrap();
        assert!(db.update_web_user_email(w1, "Foo+1@gmail.com", "foo@gmail.com", 200, 200).unwrap());
        let fetched = db.get_web_user_by_canonical_email("foo@gmail.com").unwrap().unwrap();
        assert_eq!(fetched.web_user_id, w1);
        assert_eq!(fetched.email_verified_at, 200);

        db.insert_email_verification_code(
            "register",
            "bar@qq.com",
            "bar@qq.com",
            "good_hash",
            "1.2.3.4",
            1000,
            2000,
        )
        .unwrap();
        assert_eq!(db.latest_email_code_created_at("bar@qq.com", "register").unwrap(), Some(1000));
        assert_eq!(db.count_recent_email_codes_by_email("bar@qq.com", 500).unwrap(), 1);
        assert_eq!(db.count_recent_email_codes_by_ip("1.2.3.4", 500).unwrap(), 1);

        // Wrong attempts increment until max_attempts = 2
        assert!(!db.verify_and_consume_email_code("register", "bar@qq.com", "bad", 1500, 2).unwrap());
        assert!(!db.verify_and_consume_email_code("register", "bar@qq.com", "bad", 1500, 2).unwrap());
        // Now locked out even with right hash
        assert!(!db.verify_and_consume_email_code("register", "bar@qq.com", "good_hash", 1500, 2).unwrap());

        // Fresh code succeeds and cannot be reused
        db.insert_email_verification_code(
            "register",
            "bar@qq.com",
            "bar@qq.com",
            "good_hash_2",
            "1.2.3.4",
            3000,
            4000,
        )
        .unwrap();
        assert!(db.verify_and_consume_email_code("register", "bar@qq.com", "good_hash_2", 3500, 5).unwrap());
        assert!(!db.verify_and_consume_email_code("register", "bar@qq.com", "good_hash_2", 3500, 5).unwrap());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
