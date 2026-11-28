<?php

declare(strict_types=1);

namespace Php2rustDemoTheme;

function setup(): void
{
    add_theme_support('title-tag');
}

add_action('after_setup_theme', __NAMESPACE__ . '\setup');

// The tagline is the plugin's setting; the theme reads the option, not the plugin's code.
function tagline(): string
{
    $value = get_option('php2rust_demo_tagline');

    return is_string($value) ? $value : '';
}

function open_page(string $heading): void
{
    echo "<!DOCTYPE html>\n<html ";
    language_attributes();
    echo ">\n<head>\n<meta charset=\"" . esc_attr(get_bloginfo('charset')) . "\">\n";
    wp_head();
    echo "</head>\n<body>\n<header>\n";
    echo '<a href="' . esc_url(home_url('/')) . '">' . esc_html(get_bloginfo('name')) . "</a>\n";
    echo '<p class="tagline">' . esc_html(tagline()) . "</p>\n</header>\n<main>\n";
    echo '<h1>' . esc_html($heading) . "</h1>\n";
}

function close_page(): void
{
    echo "</main>\n";
    wp_footer();
    echo "</body>\n</html>\n";
}

/**
 * The titles of every published book, by title.
 *
 * @return list<string>
 */
function book_titles(): array
{
    $query = new \WP_Query([
        'post_type' => 'demo_book',
        'post_status' => 'publish',
        'orderby' => 'title',
        'order' => 'ASC',
        'posts_per_page' => -1,
    ]);
    $titles = [];
    foreach ($query->posts as $post) {
        if ($post instanceof \WP_Post) {
            $titles[] = get_the_title($post);
        }
    }

    return $titles;
}
