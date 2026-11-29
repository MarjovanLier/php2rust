<?php

declare(strict_types=1);

final class Names
{
    public function uses(string $name, string $pattern): string
    {
        $a = self::wrap($pattern, ' ', $name);
        $b = self::wrap(pattern: '#a#', replacement: 'b', subject: $name);
        $c = $this->wrap('#a#', 'b', $name);
        return $a . $b . $c;
    }

    public static function open(string $pattern, string $subject): string
    {
        return preg_replace($pattern, '', $subject) ?? '';
    }

    private static function wrap(string $pattern, string $replacement, string $subject): string
    {
        return preg_replace($pattern, $replacement, $subject) ?? $subject;
    }

    private static function swapped(string $pattern, string $replacement, string $subject): string
    {
        return preg_replace($pattern, $subject, $replacement) ?? '';
    }

    public function calls(string $name): string
    {
        return self::swapped('#a#', 'b', $name);
    }
}
