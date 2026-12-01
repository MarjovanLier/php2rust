<?php

declare(strict_types=1);

// empty() of anything but a list reads PHP's truthiness, so it stops.
function tested(string $text, int $count, ?string $maybe): bool
{
    return empty($text) || empty($count) || empty($maybe);
}

echo tested('0', 0, null) ? 'yes' : 'no', "\n";
