<?php

declare(strict_types=1);

final class Prefixes
{
    private const string PREFIX = '#(?<!\p{L})((?:[Mm]a?c)+)(?! )([a-z]?)#u';

    public static function capitalise(string $lastName): string
    {
        $parts = preg_split(self::PREFIX, $lastName, flags: PREG_SPLIT_DELIM_CAPTURE);
        if ($parts === false) {
            return $lastName;
        }

        $fixed = '';
        foreach ($parts as $index => $part) {
            $fixed .= match ($index % 3) {
                1 => str_replace('m', replace: 'M', subject: $part),
                2 => strtoupper($part),
                default => $part,
            };
        }

        return $fixed;
    }

    public static function pieces(string $text): string
    {
        $parts = preg_split('#(a)|(b)#u', $text, -1, PREG_SPLIT_DELIM_CAPTURE);
        $plain = preg_split('/[,;]\P{L}?/u', $text);
        if ($parts !== false && $plain !== false) {
            return implode('|', $parts) . ' ' . implode('|', $plain);
        }
        return '';
    }
}

$names = ['mcdonald', 'macmillan', 'o\'mcx', 'mac donald', 'x-mcy', 'émcdo', '1macmac',
    'mcmac ab', "\u{4e2d}mcb", 'mc', 'Mac', 'mamc', 'mcéa'];
foreach ($names as $name) {
    echo '[', Prefixes::capitalise($name), "]\n";
}
foreach (['xaybz', 'a,b;c', ',1x', 'é,é', ''] as $text) {
    echo '[', Prefixes::pieces($text), "]\n";
}
