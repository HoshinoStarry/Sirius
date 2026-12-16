use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AssetSourceConfig {
    LocalZipDir {
        id: String,
        name: String,
        path: String,
        #[serde(default = "default_true")]
        enabled: bool,
    },
    GitHubRelease {
        id: String,
        name: String,
        repo: String,
        tag: String,
        #[serde(default)]
        mirror_prefix: String,
        #[serde(default)]
        token: String,
        #[serde(default = "default_platforms")]
        platforms: Vec<String>,
        #[serde(default = "default_true")]
        enabled: bool,
    },
    CustomZipManifest {
        id: String,
        name: String,
        #[serde(default)]
        manifest_url: String,
        #[serde(default)]
        base_url: String,
        #[serde(default)]
        entries: Vec<CustomZipEntry>,
        #[serde(default = "default_true")]
        enabled: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomZipEntry {
    pub category: String,
    pub platform: String,
    pub url: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RealtimeMode {
    /// Cleartext HTTP/2 (h2c) — works with unpatched client when multi_real_time_server_url uses http://
    H2c,
    /// TLS HTTP/2 with user-supplied PEM cert & key (e.g. sirius_002 cert+key)
    TlsCustom { cert_path: String, key_path: String },
    /// Disabled (returns empty URL or refuses)
    Disabled,
}

impl Default for RealtimeMode {
    fn default() -> Self {
        Self::H2c
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SensitiveWordFilterConfig {
    pub enabled: bool,
    /// "reject" (reject submission) or "mask" (replace matched segments with '*')
    pub action: String,
    pub enable_builtin_cn_lexicon: bool,
    pub extra_words_file: String,
    pub custom_words: Vec<String>,
    pub whitelist_words: Vec<String>,
}

impl Default for SensitiveWordFilterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            action: "reject".to_string(),
            enable_builtin_cn_lexicon: true,
            extra_words_file: String::new(),
            custom_words: Vec::new(),
            whitelist_words: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerPortalConfig {
    pub enabled: bool,
    pub allow_web_registration: bool,
    pub allow_chart_submissions: bool,
    pub auto_approve_custom_charts: bool,
    pub allow_self_unlock_all_music: bool,
    pub allow_self_grant_resources: bool,
    pub allow_self_max_enhance: bool,
    pub site_title: String,
    #[serde(default)]
    pub site_logo_url: String,
    pub site_notice: String,
    #[serde(default = "default_chart_viewer_url")]
    pub chart_viewer_url: String,
    #[serde(default)]
    pub public_portal_url: String,
    #[serde(default)]
    pub guest_register_guide: String,
}

fn default_chart_viewer_url() -> String {
    "https://teamopensirius.github.io/SiriusChartViewer/".to_string()
}

impl Default for PlayerPortalConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_web_registration: true,
            allow_chart_submissions: true,
            auto_approve_custom_charts: false,
            allow_self_unlock_all_music: false,
            allow_self_grant_resources: false,
            allow_self_max_enhance: false,
            site_title: "Sirius".to_string(),
            site_logo_url: String::new(),
            site_notice: String::new(),
            chart_viewer_url: default_chart_viewer_url(),
            public_portal_url: String::new(),
            guest_register_guide: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteForwardConfig {
    pub enabled: bool,
    pub api_url: String,
    pub asset_url: String,
    pub realtime_target: String,
    pub forward_assets: bool,
    pub forward_realtime: bool,
    pub allow_insecure_tls: bool,
}

impl Default for RemoteForwardConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            api_url: String::new(),
            asset_url: String::new(),
            realtime_target: String::new(),
            forward_assets: true,
            forward_realtime: true,
            allow_insecure_tls: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WebDavAssetConfig {
    pub enabled: bool,
    pub base_url: String,
    pub username: String,
    pub password: String,
    pub root_prefix: String,
    pub allow_insecure_tls: bool,
    #[serde(default)]
    pub redirect_client: bool,
}

impl Default for WebDavAssetConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: String::new(),
            username: String::new(),
            password: String::new(),
            root_prefix: String::new(),
            allow_insecure_tls: false,
            redirect_client: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct S3AssetConfig {
    pub enabled: bool,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub path_style: bool,
    pub public_base_url: String,
    pub allow_insecure_tls: bool,
}

impl Default for S3AssetConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: String::new(),
            region: "auto".to_string(),
            bucket: String::new(),
            prefix: String::new(),
            access_key_id: String::new(),
            secret_access_key: String::new(),
            path_style: true,
            public_base_url: String::new(),
            allow_insecure_tls: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UgcStorageConfig {
    pub enabled: bool,
    pub endpoint: String,
    pub auth_token: String,
    pub public_base_url: String,
    pub allow_insecure_tls: bool,
}

impl Default for UgcStorageConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: String::new(),
            auth_token: String::new(),
            public_base_url: String::new(),
            allow_insecure_tls: false,
        }
    }
}

pub fn default_mainstream_email_domains() -> Vec<String> {
    [
        "qq.com",
        "foxmail.com",
        "163.com",
        "126.com",
        "yeah.net",
        "aliyun.com",
        "sina.com",
        "sina.cn",
        "gmail.com",
        "googlemail.com",
        "outlook.com",
        "hotmail.com",
        "live.com",
        "msn.com",
        "icloud.com",
        "me.com",
        "mac.com",
        "yahoo.com",
        "yahoo.co.jp",
        "proton.me",
        "protonmail.com",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn default_email_provider() -> String {
    "smtp".to_string()
}
fn default_smtp_port() -> u16 {
    465
}
fn default_smtp_tls() -> String {
    "tls".to_string()
}
fn default_from_name() -> String {
    "Sirius".to_string()
}
fn default_code_ttl() -> i64 {
    600
}
fn default_resend_cooldown() -> i64 {
    60
}
fn default_max_per_email_hour() -> i64 {
    5
}
fn default_max_per_ip_hour() -> i64 {
    10
}
fn default_max_verify_attempts() -> i64 {
    5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EmailVerificationConfig {
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub require_on_register: bool,
    #[serde(default = "default_mainstream_email_domains")]
    pub allowed_domains: Vec<String>,
    /// "smtp" | "http_resend" | "http_webhook"
    #[serde(default = "default_email_provider")]
    pub provider: String,
    pub smtp_host: String,
    #[serde(default = "default_smtp_port")]
    pub smtp_port: u16,
    /// "tls" | "starttls" | "none"
    #[serde(default = "default_smtp_tls")]
    pub smtp_tls: String,
    pub smtp_username: String,
    pub smtp_password: String,
    pub http_endpoint: String,
    pub http_api_key: String,
    pub from_email: String,
    #[serde(default = "default_from_name")]
    pub from_name: String,
    #[serde(default = "default_code_ttl")]
    pub code_ttl_seconds: i64,
    #[serde(default = "default_resend_cooldown")]
    pub resend_cooldown_seconds: i64,
    #[serde(default = "default_max_per_email_hour")]
    pub max_per_email_per_hour: i64,
    #[serde(default = "default_max_per_ip_hour")]
    pub max_per_ip_per_hour: i64,
    #[serde(default = "default_max_verify_attempts")]
    pub max_verify_attempts: i64,
}

impl Default for EmailVerificationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            require_on_register: true,
            allowed_domains: default_mainstream_email_domains(),
            provider: default_email_provider(),
            smtp_host: String::new(),
            smtp_port: default_smtp_port(),
            smtp_tls: default_smtp_tls(),
            smtp_username: String::new(),
            smtp_password: String::new(),
            http_endpoint: String::new(),
            http_api_key: String::new(),
            from_email: String::new(),
            from_name: default_from_name(),
            code_ttl_seconds: default_code_ttl(),
            resend_cooldown_seconds: default_resend_cooldown(),
            max_per_email_per_hour: default_max_per_email_hour(),
            max_per_ip_per_hour: default_max_per_ip_hour(),
            max_verify_attempts: default_max_verify_attempts(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientPatcherConfig {
    pub enabled: bool,
    pub auto_patch_on_start: bool,
    pub originals_dir: String,
    pub api_endpoint_url: String,
    pub support_url: String,
    pub android_source_file: String,
    pub ios_source_file: String,
    pub download_filename_prefix: String,
    pub require_login_to_download: bool,
}

impl Default for ClientPatcherConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_patch_on_start: true,
            originals_dir: String::new(),
            api_endpoint_url: String::new(),
            support_url: String::new(),
            android_source_file: String::new(),
            ios_source_file: String::new(),
            download_filename_prefix: "Sirius".to_string(),
            require_login_to_download: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TurnstileConfig {
    pub enabled: bool,
    pub site_key: String,
    pub secret_key: String,
    pub expected_hostnames: Vec<String>,
}

impl Default for TurnstileConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            site_key: String::new(),
            secret_key: String::new(),
            expected_hostnames: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameConstants {
    #[serde(default = "default_rank_xp")]
    pub rank_xp_per_stamina: f64,
    #[serde(default = "default_lesson_star")]
    pub lesson_star_points: i64,
    #[serde(default = "default_lesson_xp")]
    pub lesson_rank_xp: i64,
    #[serde(default = "default_course_free")]
    pub course_free_attempts: i64,
    #[serde(default = "default_true")]
    pub waive_missing_course_tickets: bool,
    #[serde(default)]
    pub unlimited_attempts: bool,
}

impl Default for GameConstants {
    fn default() -> Self {
        Self {
            rank_xp_per_stamina: 4.5,
            lesson_star_points: 250,
            lesson_rank_xp: 1500,
            course_free_attempts: 2,
            waive_missing_course_tickets: true,
            unlimited_attempts: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub data_dir: String,
    #[serde(default = "default_bind_addr")]
    pub bind_addr: String,
    #[serde(default = "default_http_port")]
    pub http_port: u16,
    #[serde(default = "default_https_port")]
    pub https_port: u16,
    #[serde(default = "default_realtime_port")]
    pub realtime_port: u16,
    #[serde(default = "default_proxy_port")]
    pub proxy_port: u16,
    #[serde(default = "default_server_version")]
    pub server_version: String,
    #[serde(default = "default_asset_version")]
    pub asset_version: String,
    #[serde(default = "default_master_ts")]
    pub master_data_publish_timestamp: i64,
    #[serde(default = "default_fm_flags")]
    pub feature_maintenance_flags: String,
    #[serde(default)]
    pub maintenance: bool,
    #[serde(default)]
    pub maintenance_message: String,
    #[serde(default = "default_stamina_sec")]
    pub stamina_recovery_seconds: i64,
    #[serde(default = "default_true")]
    pub grant_music_tickets: bool,
    #[serde(default = "default_jwt_secret")]
    pub jwt_secret: String,
    #[serde(default)]
    pub realtime_mode: RealtimeMode,
    /// Optional database URL (empty = local SQLite at data_dir/sod.db; mysql://... = MySQL backend)
    #[serde(default)]
    pub database_url: String,
    /// Optional upstream server-of-dreams URL to proxy /api/* requests instead of local handlers
    #[serde(default)]
    pub upstream_api_url: Option<String>,
    /// Priority-ordered asset sources
    #[serde(default = "default_asset_sources")]
    pub asset_sources: Vec<AssetSourceConfig>,
    /// Bounded LRU disk cache max size in MB (0 = disabled, stream purely)
    #[serde(default = "default_cache_mb")]
    pub asset_cache_max_mb: u64,
    /// Upstream DNS for non-game domains forwarded out of TUN
    #[serde(default = "default_dns_upstream")]
    pub dns_upstream: String,
    /// Additional domain -> IPv4 overrides for Fake DNS
    #[serde(default)]
    pub custom_domains: HashMap<String, String>,
    /// Android per-app VPN targeting com.kms.worlddaistar
    #[serde(default = "default_true")]
    pub per_app_vpn: bool,
    /// Enable LAN sharing + built-in DNS server
    #[serde(default)]
    pub lan_enabled: bool,
    /// Optional manual LAN IPv4 (empty = auto-detect Wi-Fi/LAN IP)
    #[serde(default)]
    pub lan_ip_override: String,
    /// LAN DNS server UDP port (5353 for non-root mobile, 53 on desktop/root)
    #[serde(default = "default_lan_dns_port")]
    pub lan_dns_port: u16,
    /// LAN HTTP / HTTPS / Realtime ports when lan_enabled is true
    #[serde(default = "default_http_port")]
    pub lan_http_port: u16,
    #[serde(default = "default_https_port")]
    pub lan_https_port: u16,
    #[serde(default = "default_realtime_port")]
    pub lan_realtime_port: u16,
    /// Enable iOS Dynamic Island / Live Activity & Android Live Updates notifications
    #[serde(default = "default_true")]
    pub live_notifications_enabled: bool,
    /// Automatically start VPN when opening the mobile app (default false = manual VPN)
    #[serde(default)]
    pub auto_start_vpn: bool,
    /// Unlock all songs (including Stella & Olivier difficulties and music videos) for every account
    #[serde(default)]
    pub unlock_all_music: bool,
    /// Optional admin API token protecting /_sod/* endpoints in server deployments
    #[serde(default)]
    pub admin_token: String,
    /// Optional directory containing compiled Flutter Web admin frontend (index.html)
    #[serde(default)]
    pub web_dir: String,
    /// Optional pre-unpacked asset root (e.g. /opt/server-of-dreams/_data/assets)
    #[serde(default)]
    pub local_assets_dir: String,
    /// Optional public CDN base URL returned in /api/Environment `asset_url`
    #[serde(default)]
    pub public_asset_url: String,
    /// Optional public CDN base URL returned in /api/Environment `static_content_url`
    #[serde(default)]
    pub public_static_content_url: String,
    /// Optional public API base URL returned in /api/Environment and used by client patcher
    #[serde(default)]
    pub public_api_url: String,
    /// Optional public Realtime server URL returned in /api/Environment
    #[serde(default)]
    pub public_realtime_url: String,
    /// Automatic client APK/IPA patcher & download distribution settings
    #[serde(default)]
    pub client_patcher: ClientPatcherConfig,
    /// Disable ZIP streaming index & catalogs (recommended for server deployments with unpacked storage)
    #[serde(default)]
    pub disable_zip_streaming: bool,
    /// Optional WebDAV unpacked asset storage backend
    #[serde(default)]
    pub webdav_assets: WebDavAssetConfig,
    /// Optional S3 / R2 / MinIO / OSS unpacked asset storage backend
    #[serde(default)]
    pub s3_assets: S3AssetConfig,
    /// Optional Cloudflare R2 UGC storage backend (custom_charts, static_uploads, photos)
    #[serde(default)]
    pub ugc_storage: UgcStorageConfig,
    /// Optional external Criware audio converter command ({input}, {acb}, {awb}, {music_id})
    #[serde(default)]
    pub criware_converter_cmd: String,
    /// Disallow anonymous in-game guest registration (/api/Account/Register) and require Web Portal takeover login
    #[serde(default)]
    pub require_web_takeover_login: bool,
    /// Global GitHub mirror prefix applied to GitHub asset URLs (empty = direct GitHub)
    #[serde(default = "default_github_mirror")]
    pub github_mirror: String,
    /// Constants matching server-of-dreams constants.yml
    #[serde(default)]
    pub constants: GameConstants,
    /// Player-facing web portal & self-service configuration
    #[serde(default)]
    pub player_portal: PlayerPortalConfig,
    /// Optional remote game server forwarding (used by single-player mobile mode)
    #[serde(default)]
    pub remote_forward: RemoteForwardConfig,
    /// Mainland China sensitive word filter & self-maintenance configuration
    #[serde(default)]
    pub sensitive_word_filter: SensitiveWordFilterConfig,
    /// Mainstream-provider email verification & password recovery configuration
    #[serde(default)]
    pub email_verification: EmailVerificationConfig,
    /// Cloudflare Turnstile bot verification configuration
    #[serde(default)]
    pub turnstile: TurnstileConfig,
}

fn default_true() -> bool {
    true
}
fn default_platforms() -> Vec<String> {
    vec!["android".to_string(), "ios".to_string()]
}
fn default_bind_addr() -> String {
    "127.0.0.1".to_string()
}
fn default_http_port() -> u16 {
    18080
}
fn default_https_port() -> u16 {
    18443
}
fn default_realtime_port() -> u16 {
    18444
}
fn default_proxy_port() -> u16 {
    18888
}
fn default_server_version() -> String {
    "2.31.3".to_string()
}
fn default_asset_version() -> String {
    "1.96.0".to_string()
}
fn default_master_ts() -> i64 {
    1790650219
}
fn default_fm_flags() -> String {
    "0".to_string()
}
fn default_stamina_sec() -> i64 {
    80
}
fn default_jwt_secret() -> String {
    "sod-mobile-local-jwt-secret-change-me".to_string()
}
fn default_cache_mb() -> u64 {
    512
}
fn default_dns_upstream() -> String {
    "223.5.5.5:53".to_string()
}
fn default_lan_dns_port() -> u16 {
    5353
}
fn default_rank_xp() -> f64 {
    4.5
}
fn default_lesson_star() -> i64 {
    250
}
fn default_lesson_xp() -> i64 {
    1500
}
fn default_course_free() -> i64 {
    2
}
fn default_github_mirror() -> String {
    "https://gh-proxy.com/".to_string()
}

pub fn default_asset_sources() -> Vec<AssetSourceConfig> {
    vec![
        AssetSourceConfig::LocalZipDir {
            id: "local-zips".to_string(),
            name: "本地 ZIP 目录".to_string(),
            path: "".to_string(),
            enabled: true,
        },
        AssetSourceConfig::GitHubRelease {
            id: "github-asset-of-dreams".to_string(),
            name: "asset-of-dreams (GitHub Release)".to_string(),
            repo: "Ryota537/asset-of-dreams".to_string(),
            tag: "1.96.0-7".to_string(),
            mirror_prefix: "".to_string(),
            token: "".to_string(),
            platforms: default_platforms(),
            enabled: true,
        },
    ]
}

impl AppConfig {
    pub fn default_with_data_dir(data_dir: impl AsRef<Path>) -> Self {
        let dir = data_dir.as_ref().to_string_lossy().to_string();
        let local_zips = PathBuf::from(&dir).join("zips").to_string_lossy().to_string();
        let mut sources = default_asset_sources();
        if let Some(AssetSourceConfig::LocalZipDir { path, .. }) = sources.first_mut() {
            *path = local_zips;
        }
        Self {
            data_dir: dir,
            bind_addr: default_bind_addr(),
            http_port: default_http_port(),
            https_port: default_https_port(),
            realtime_port: default_realtime_port(),
            proxy_port: default_proxy_port(),
            server_version: default_server_version(),
            asset_version: default_asset_version(),
            master_data_publish_timestamp: default_master_ts(),
            feature_maintenance_flags: default_fm_flags(),
            maintenance: false,
            maintenance_message: String::new(),
            stamina_recovery_seconds: default_stamina_sec(),
            grant_music_tickets: true,
            jwt_secret: default_jwt_secret(),
            realtime_mode: RealtimeMode::H2c,
            database_url: String::new(),
            upstream_api_url: None,
            asset_sources: sources,
            asset_cache_max_mb: default_cache_mb(),
            dns_upstream: default_dns_upstream(),
            custom_domains: HashMap::new(),
            per_app_vpn: true,
            lan_enabled: false,
            lan_ip_override: String::new(),
            lan_dns_port: default_lan_dns_port(),
            lan_http_port: default_http_port(),
            lan_https_port: default_https_port(),
            lan_realtime_port: default_realtime_port(),
            live_notifications_enabled: true,
            auto_start_vpn: false,
            unlock_all_music: false,
            admin_token: String::new(),
            web_dir: String::new(),
            local_assets_dir: String::new(),
            public_asset_url: String::new(),
            public_static_content_url: String::new(),
            public_api_url: String::new(),
            public_realtime_url: String::new(),
            client_patcher: ClientPatcherConfig::default(),
            disable_zip_streaming: false,
            webdav_assets: WebDavAssetConfig::default(),
            s3_assets: S3AssetConfig::default(),
            ugc_storage: UgcStorageConfig::default(),
            criware_converter_cmd: String::new(),
            require_web_takeover_login: false,
            github_mirror: default_github_mirror(),
            constants: GameConstants::default(),
            player_portal: PlayerPortalConfig::default(),
            remote_forward: RemoteForwardConfig::default(),
            sensitive_word_filter: SensitiveWordFilterConfig::default(),
            email_verification: EmailVerificationConfig::default(),
            turnstile: TurnstileConfig::default(),
        }
    }

    pub fn load_or_create(data_dir: impl AsRef<Path>) -> anyhow::Result<Self> {
        let dir = data_dir.as_ref();
        std::fs::create_dir_all(dir)?;
        let cfg_path = dir.join("config.json");
        if cfg_path.is_file() {
            let text = std::fs::read_to_string(&cfg_path)?;
            let mut cfg: AppConfig = serde_json::from_str(&text)?;
            if cfg.data_dir.is_empty() {
                cfg.data_dir = dir.to_string_lossy().to_string();
            }
            Ok(cfg)
        } else {
            let cfg = Self::default_with_data_dir(dir);
            cfg.save()?;
            Ok(cfg)
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let dir = Path::new(&self.data_dir);
        std::fs::create_dir_all(dir)?;
        let cfg_path = dir.join("config.json");
        std::fs::write(cfg_path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn db_path(&self) -> PathBuf {
        Path::new(&self.data_dir).join("sod.db")
    }

    pub fn cache_dir(&self) -> PathBuf {
        Path::new(&self.data_dir).join("asset_cache")
    }

    pub fn certs_dir(&self) -> PathBuf {
        Path::new(&self.data_dir).join("certs")
    }

    pub fn masterdata_dir(&self) -> PathBuf {
        Path::new(&self.data_dir).join("masterdata")
    }

    pub fn exports_dir(&self) -> PathBuf {
        Path::new(&self.data_dir).join("exports")
    }

    pub fn custom_charts_dir(&self) -> PathBuf {
        Path::new(&self.data_dir).join("custom_charts")
    }

    pub fn static_uploads_dir(&self) -> PathBuf {
        Path::new(&self.data_dir).join("static_uploads")
    }

    pub fn photos_dir(&self) -> PathBuf {
        Path::new(&self.data_dir).join("photos")
    }

    pub fn default_sensitive_words_file(&self) -> PathBuf {
        Path::new(&self.data_dir).join("sensitive_words.txt")
    }

    pub fn image_cache_dir(&self) -> PathBuf {
        Path::new(&self.data_dir).join("image_cache")
    }

    pub fn clients_dir(&self) -> PathBuf {
        Path::new(&self.data_dir).join("clients")
    }

    pub fn clients_originals_dir(&self) -> PathBuf {
        let custom = self.client_patcher.originals_dir.trim();
        if custom.is_empty() {
            self.clients_dir().join("originals")
        } else {
            PathBuf::from(custom)
        }
    }

    pub fn clients_patched_dir(&self) -> PathBuf {
        self.clients_dir().join("patched")
    }

    pub fn resolved_web_dir(&self) -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if !self.web_dir.trim().is_empty() {
            candidates.push(PathBuf::from(self.web_dir.trim()));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                candidates.push(exe_dir.join("web"));
            }
        }
        candidates.push(Path::new(&self.data_dir).join("web"));
        candidates.push(PathBuf::from("./web"));
        candidates.push(PathBuf::from("./app/build/web"));
        candidates.push(PathBuf::from("../app/build/web"));
        candidates
            .into_iter()
            .find(|dir| dir.join("index.html").is_file())
    }
}
