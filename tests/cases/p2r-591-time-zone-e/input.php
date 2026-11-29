<?php

declare(strict_types=1);

function read(string $text): string
{
    $date = DateTime::createFromFormat('!e\#Y-m-d H', $text);
    if ($date instanceof DateTime) {
        return $date->format('Y-m-d H:i:s');
    }
    return 'false';
}

foreach (['UTC#2024-02-29 05', 'utc#2024-02-29 05', 'Utc#2023-02-29 24', '#2024-02-29 05',
    'UTC2024-02-29 05', 'UTC #2024-02-29 05', 'UTC'] as $text) {
    echo '[', read($text), "]\n";
}
