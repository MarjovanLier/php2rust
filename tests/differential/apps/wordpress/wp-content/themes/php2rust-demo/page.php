<?php

declare(strict_types=1);

use function Php2rustDemoTheme\close_page;
use function Php2rustDemoTheme\open_page;

the_post();
open_page(get_the_title());
echo "<section>\n";
the_content();
echo "</section>\n";
close_page();
