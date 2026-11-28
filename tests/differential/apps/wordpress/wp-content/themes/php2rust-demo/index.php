<?php

declare(strict_types=1);

use function Php2rustDemoTheme\book_titles;
use function Php2rustDemoTheme\close_page;
use function Php2rustDemoTheme\open_page;

open_page('Latest posts');
if (have_posts()) {
    echo "<ul class=\"posts\">\n";
    while (have_posts()) {
        the_post();
        $link = get_permalink();
        echo '<li><a href="' . esc_url(is_string($link) ? $link : '') . '">'
            . esc_html(get_the_title()) . '</a> ' . esc_html(get_the_date('Y-m-d')) . "</li>\n";
    }
    echo "</ul>\n";
} else {
    echo "<p>Nothing yet.</p>\n";
}
echo "<h2>Books</h2>\n<ul class=\"books\">\n";
foreach (book_titles() as $title) {
    echo '<li>' . esc_html($title) . "</li>\n";
}
echo "</ul>\n";
close_page();
