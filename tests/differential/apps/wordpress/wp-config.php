<?php

// The configuration of the demo site, written by hand for the php2rust tests. The site runs on
// SQLite through the SQLite Database Integration plugin, so no MySQL setting is read. The keys
// and salts are fixed on purpose: they are not secret, and they keep each run's output equal.

declare(strict_types=1);

define('DB_NAME', 'php2rust_demo');
define('DB_USER', '');
define('DB_PASSWORD', '');
define('DB_HOST', '');
define('DB_CHARSET', 'utf8mb4');
define('DB_COLLATE', '');
define('DB_DIR', __DIR__ . '/wp-content/database/');
define('DB_FILE', 'demo.sqlite');

define('AUTH_KEY', 'php2rust-demo-auth-key');
define('SECURE_AUTH_KEY', 'php2rust-demo-secure-auth-key');
define('LOGGED_IN_KEY', 'php2rust-demo-logged-in-key');
define('NONCE_KEY', 'php2rust-demo-nonce-key');
define('AUTH_SALT', 'php2rust-demo-auth-salt');
define('SECURE_AUTH_SALT', 'php2rust-demo-secure-auth-salt');
define('LOGGED_IN_SALT', 'php2rust-demo-logged-in-salt');
define('NONCE_SALT', 'php2rust-demo-nonce-salt');

$home = getenv('PHP2RUST_WP_HOME');
define('WP_HOME', is_string($home) && $home !== '' ? $home : 'http://127.0.0.1:8737');
define('WP_SITEURL', WP_HOME);

// Every notice and deprecation goes to the log the run reads, never into a page.
define('WP_DEBUG', true);
define('WP_DEBUG_DISPLAY', false);
define('WP_DEBUG_LOG', __DIR__ . '/wp-content/debug.log');
define('DISABLE_WP_CRON', true);
define('AUTOMATIC_UPDATER_DISABLED', true);
define('WP_HTTP_BLOCK_EXTERNAL', true);

$table_prefix = 'wp_';

if (!defined('ABSPATH')) {
    define('ABSPATH', __DIR__ . '/');
}

require_once ABSPATH . 'wp-settings.php';
