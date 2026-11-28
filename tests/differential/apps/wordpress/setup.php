<?php

// Installs the demo site into a new SQLite database: the run script calls it once, from the
// command line, in a site that it assembled from the corpus release and these files. The
// posts get fixed dates, so each run gives the same pages.

declare(strict_types=1);

$site = __DIR__;
$sqlite = 'sqlite-database-integration';

// The plugin's db.php drop-in, as the plugin itself writes it when it is activated.
$dropin = file_get_contents("$site/wp-content/plugins/$sqlite/db.copy");
if ($dropin === false) {
    fwrite(STDERR, "the SQLite plugin is missing\n");
    exit(1);
}
file_put_contents("$site/wp-content/db.php", str_replace(
    ['{SQLITE_IMPLEMENTATION_FOLDER_PATH}', '{SQLITE_PLUGIN}'],
    ["$site/wp-content/plugins/$sqlite", "$sqlite/load.php"],
    $dropin,
));

define('WP_INSTALLING', true);
require "$site/wp-load.php";
require_once ABSPATH . 'wp-admin/includes/upgrade.php';
require_once ABSPATH . 'wp-admin/includes/plugin.php';

// wp_install() mails the new site's details to the admin address; a test run sends no mail.
add_filter('pre_wp_mail', static fn (): bool => true);
wp_install('php2rust demo', 'demo', 'demo@example.invalid', false, '', 'demo-password-not-secret');

// wp_install() writes a post, a page and a draft dated now; the site keeps only its own rows.
foreach (get_posts(['post_type' => 'any', 'post_status' => 'any', 'numberposts' => -1]) as $post) {
    wp_delete_post($post->ID, true);
}
switch_theme('php2rust-demo');
$activated = activate_plugin('php2rust-demo/php2rust-demo.php');
if (is_wp_error($activated)) {
    fwrite(STDERR, $activated->get_error_message() . "\n");
    exit(1);
}

$rows = [
    ['post', 'First notes', "A first post.\n\n[demo_greeting name=\"Ada\"]", '2026-01-05 10:00:00'],
    ['post', 'Second notes', "Another post, with <em>markup</em> & an ampersand.\n\n[demo_greeting]", '2026-02-07 09:30:00'],
    ['page', 'About', 'This site exists to test php2rust.', '2026-01-01 08:00:00'],
    ['demo_book', 'Zen of Rust', 'A book about Rust.', '2026-03-01 12:00:00'],
    ['demo_book', 'A PHP Primer', 'A book about PHP.', '2026-03-02 12:00:00'],
];
foreach ($rows as [$type, $title, $content, $date]) {
    $id = wp_insert_post([
        'post_type' => $type,
        'post_title' => $title,
        'post_content' => $content,
        'post_status' => 'publish',
        'post_date' => $date,
        'post_date_gmt' => $date,
    ], true);
    if (is_wp_error($id)) {
        fwrite(STDERR, $id->get_error_message() . "\n");
        exit(1);
    }
    echo "$type $id $title\n";
}
