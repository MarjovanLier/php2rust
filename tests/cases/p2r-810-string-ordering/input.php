<?php

declare(strict_types=1);

namespace Checks;

use function strlen;

final readonly class Digits
{
    public static function keep(string $input): string
    {
        $digits = '';
        $length = strlen($input);
        for ($position = 0; $position < $length; $position++) {
            $byte = $input[$position];
            if ($byte >= '0' && $byte <= '9') {
                $digits .= $byte;
            }
        }
        return $digits;
    }
}

function show(bool $value): string
{
    return $value ? '1' : '0';
}

function order(string $a, string $b): string
{
    return show($a < $b) . show($a <= $b) . show($a > $b) . show($a >= $b);
}

echo Digits::keep('800101 5009 087'), '|', Digits::keep('a/b:c'), '|', Digits::keep(''), "\n";
$pairs = [
    ['abc', 'b'], ['10', '9'], [' 1', '2'], ['1e3', '1000'], ['1.0', '1'], ['', '0'],
    ['0x1A', '26'], ['abc', 'abc'], ['-5', '-10'], ['.5', '0.5'], ['5.', '5'], ['1e', '1'],
    ["1\n", '1'], ['1 ', '1'], ['9223372036854775807', '9223372036854775808'],
    ['9223372036854775808', '9223372036854775809'], ['-9223372036854775808 ', '-9223372036854775808'],
    ['99999999999999999999', '1e20'], ['1e999', '2e999'], ['-1e999', '1e999'], ['NAN', 'INF'],
    ['007', '7'], ['+3', '3'], ['-0', '0'], ['1e-400', '0'], ['Z', 'a'],
];
foreach ($pairs as $pair) {
    echo order($pair[0], $pair[1]), ' ', order($pair[1], $pair[0]), "\n";
}
