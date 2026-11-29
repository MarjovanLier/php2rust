<?php

declare(strict_types=1);

final class Text
{
    private const string TRIM_CHARACTERS = " \t\n\r\0\x0B";

    public const string DOTS = '..';

    public static function trim(string $string, string $characters = self::TRIM_CHARACTERS): string
    {
        return trim($string, $characters);
    }

    public static function wrap(string $text, string $around = Text::DOTS): string
    {
        return $around . $text . $around;
    }

    public static function marked(string $text, string $prefix = Later::MARK): string
    {
        return $prefix . $text;
    }
}

final class Later
{
    public const string MARK = '#';
}

enum Mark: string
{
    case Star = '*';

    public const string BAR = '|';
}

function mark(string $text, string $bar = Mark::BAR, Mark $case = Mark::Star): string
{
    return $bar . $text . $case->value;
}

echo '[', Text::trim("\t x \n"), '][', Text::trim('xxaxx', 'x'), "]\n";
echo Text::wrap('a'), ' ', Text::wrap('a', '-'), ' ', mark('b'), ' ', mark('b', '+'), ' ', Text::marked('c'), "\n";
