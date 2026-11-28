<?php

/**
 * Plugin Name: php2rust demo
 * Description: A small plugin written by hand for the php2rust tests: a book post type, a tagline setting, a shortcode and a title filter.
 * Version: 1.0.0
 * Requires PHP: 8.3
 */

declare(strict_types=1);

namespace Php2rustDemo;

const TAGLINE_OPTION = 'php2rust_demo_tagline';
const TAGLINE_DEFAULT = 'Notes from a small site';

function register_book_type(): void
{
    register_post_type('demo_book', [
        'label' => 'Books',
        'public' => true,
        'has_archive' => false,
        'supports' => ['title', 'editor'],
    ]);
}

// The default is what get_option() gives while no row holds the option.
function register_tagline(): void
{
    register_setting('general', TAGLINE_OPTION, [
        'type' => 'string',
        'default' => TAGLINE_DEFAULT,
        'sanitize_callback' => 'sanitize_text_field',
    ]);
}

/**
 * WordPress passes an empty string when the shortcode has no attributes.
 *
 * @param array<string, string>|string $attributes
 */
function greeting(array|string $attributes): string
{
    $given = is_array($attributes) ? $attributes : [];
    $values = shortcode_atts(['name' => 'reader'], $given, 'demo_greeting');

    return '<span class="demo-greeting">Hello, ' . esc_html($values['name']) . '!</span>';
}

function mark_books(string $title, int $id = 0): string
{
    if ($id !== 0 && get_post_type($id) === 'demo_book') {
        return $title . ' (book)';
    }

    return $title;
}

// A header an http case can name, sent only on a book's own page.
function mark_book_page(): void
{
    if (is_singular('demo_book')) {
        header('X-Demo-Book: yes');
    }
}

add_action('init', __NAMESPACE__ . '\register_book_type');
add_action('init', __NAMESPACE__ . '\register_tagline');
add_action('template_redirect', __NAMESPACE__ . '\mark_book_page');
add_shortcode('demo_greeting', __NAMESPACE__ . '\greeting');
add_filter('the_title', __NAMESPACE__ . '\mark_books', 10, 2);
