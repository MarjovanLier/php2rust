<?php

declare(strict_types=1);

namespace Strings;

// A table of the kind the library keeps in a file of its own, read through strtr.
final readonly class Accents
{
    public const array MAP = ['é' => 'e', 'è' => 'e', 'ß' => 'ss', 'Å' => 'A'];
}
