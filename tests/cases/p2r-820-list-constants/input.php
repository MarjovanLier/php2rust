<?php

declare(strict_types=1);

namespace Checks;

use function checkdate;
use function ctype_digit;
use function substr;

final readonly class BirthDate
{
    private const array CENTURIES = ['18', '19', '20'];

    public const LABELS = ["first", 'second', "it's \"third\"", ''];

    public static function isValid(string $date): bool
    {
        if (!ctype_digit($date)) {
            return false;
        }
        foreach (self::CENTURIES as $century) {
            $year = (int) ($century . substr($date, 0, 2));
            if ($year >= 1890 && checkdate((int) substr($date, 2, 2), (int) substr($date, 4, 2), $year)) {
                return true;
            }
        }
        return false;
    }

    public static function labels(): string
    {
        $text = '';
        foreach (BirthDate::LABELS as $index => $label) {
            $text .= $index . '=' . $label . ';';
        }
        return $text;
    }
}

function show(bool $value): string
{
    return $value ? 'y' : 'n';
}

echo show(BirthDate::isValid('800101')), show(BirthDate::isValid('000229')), show(BirthDate::isValid('010229')),
    show(BirthDate::isValid('80010a')), show(BirthDate::isValid('801301')), "\n";
echo BirthDate::labels(), "\n";
