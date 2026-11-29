<?php

declare(strict_types=1);

function show(bool $ok): string
{
    return $ok ? 'y' : 'n';
}

function prefix(string $part): string
{
    return str_replace('m', replace: 'M', subject: $part);
}

$s = 'macmac Mc';
echo prefix($s), ' ', str_replace(search: 'a', replace: 'o', subject: 'banana'), "\n";
echo strlen(string: $s), ' ', intdiv(num1: 7, num2: 2), ' ', count(value: [1, 2, 3]), "\n";
echo show(fdiv(num1: 1.0, num2: 4.0) === 0.25), show(str_contains(haystack: $s, needle: 'Mc')),
    show(str_starts_with($s, needle: 'mac')), show(str_ends_with(haystack: $s, needle: 'x')),
    show(checkdate(month: 2, day: 29, year: 2023)), show(ctype_digit(text: '12')), "\n";
echo substr($s, offset: 1, length: 3), '|', trim('..x..', characters: '.'), '|', ucwords(string: 'a b'),
    '|', strtolower(string: 'AB'), '|', strtoupper('ab'), '|', str_repeat('ab', times: 2), "\n";
echo implode(separator: ',', array: explode(separator: '-', string: 'a-b-c')), '|',
    strtr('abc', from: ['ab' => 'x', 'c' => 'y']), '|', preg_replace('# {2,}#', replacement: ' ', subject: 'a   b') ?? '',
    '|', max(4, 9), "\n";
