<?php

declare(strict_types=1);

// empty() of a list is true for [] only.

/** @param list<string> $names */
function described(array $names): string
{
    if (!empty($names)) {
        return 'some ' . count($names);
    }

    return empty($names) ? 'none' : 'unreachable';
}

echo described([]), ' ', described(['a']), ' ', described(['']), "\n";
