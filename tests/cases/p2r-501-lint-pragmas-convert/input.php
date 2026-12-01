<?php

declare(strict_types=1);

// A pragma that names only rules of Mago's linter hides no analyser finding, so the
// function converts (P2R-501).
function doubled(int $value): int
{
    // @mago-expect lint:no-literal-password -- 'hashed' names a cast here
    $cast = 'hashed';

    /* @mago-ignore lint:prefer-first-class-callable */
    return $value * 2 + strlen($cast);
}

echo doubled(4), "\n";
