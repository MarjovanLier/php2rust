<?php

declare(strict_types=1);

use function Php2rustDemoTheme\close_page;
use function Php2rustDemoTheme\open_page;

the_post();
open_page(get_the_title());
echo '<p class="date">' . esc_html(get_the_date('Y-m-d')) . "</p>\n";
echo "<article>\n";
the_content();
echo "</article>\n";
close_page();
