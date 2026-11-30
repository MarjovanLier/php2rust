<?php

declare(strict_types=1);

final readonly class Hosts
{
    private const ALLOWED = ['example.test', 'localhost', '', '0'];

    public static function allowed(string $host): bool
    {
        return in_array($host, self::ALLOWED, strict: true);
    }

    public static function allowedLower(string $host): bool
    {
        return in_array(strtolower($host), Hosts::ALLOWED, true);
    }
}

function show(bool $value): string
{
    return $value ? 'y' : 'n';
}

foreach (['example.test', 'Example.test', 'localhost', '', '0', '00', 'other'] as $host) {
    echo $host, ':', show(Hosts::allowed($host)), show(Hosts::allowedLower($host)), "\n";
}
