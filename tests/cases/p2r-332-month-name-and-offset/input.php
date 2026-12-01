<?php

declare(strict_types=1);

// `F` writes the month's English name and `P` the offset of UTC (P2R-332).
for ($month = 1; $month <= 12; $month++) {
    $date = DateTime::createFromFormat('!Y-n-j', '2025-' . $month . '-4');
    if ($date !== false) {
        echo $date->format('j F Y \a\t H:i P'), "\n";
    }
}
