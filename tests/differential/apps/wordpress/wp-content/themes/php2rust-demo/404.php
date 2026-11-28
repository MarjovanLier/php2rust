<?php

declare(strict_types=1);

use function Php2rustDemoTheme\close_page;
use function Php2rustDemoTheme\open_page;

open_page('Not found');
echo '<p>Nothing lives at this address. <a href="' . esc_url(home_url('/')) . "\">Back home</a>.</p>\n";
close_page();
