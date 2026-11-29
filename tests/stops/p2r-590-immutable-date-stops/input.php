<?php

declare(strict_types=1);

function stops(string $text): string
{
    $zoned = date_create_immutable_from_format('Y', $text, new DateTimeZone('UTC'));
    $named = date_create_immutable_from_format(datetime: $text, format: 'Y');
    $mutable = DateTime::createFromFormat('Y', $text);
    $immutable = date_create_immutable_from_format('Y', $text);
    $a = $mutable instanceof DateTimeImmutable ? 'a' : '-';
    $b = $immutable instanceof DateTime ? 'b' : '-';
    $c = $immutable !== false ? $immutable->format('e') : '-';
    $d = date_create_immutable_from_format('Y-m-d T', $text) !== false ? 'd' : '-';
    return $a . $b . $c . $d . ($zoned === false ? '' : 'z') . ($named === false ? '' : 'n');
}
