<?php

declare(strict_types=1);

final class Particles
{
    private const string VAN = '#\bV(?=(?:an|on)\b)#';

    public static function lower(string $name): string
    {
        $name = preg_replace(self::VAN, 'v', $name) ?? '';
        $name = preg_replace('#\bD(?=(?:e[nrs]?|u)\b)#', 'd', $name) ?? '';
        return preg_replace('#\bL(?=[ae]\b)#', 'l', $name) ?? '';
    }
}

function marks(string $text): string
{
    $text = preg_replace('/(?<=ab|cd)x(?!y)/', '!', $text) ?? '';
    $text = preg_replace('~(?<![a-z])q~i', '?', $text) ?? '';
    return preg_replace('# {2,}#', ' ', $text) ?? '';
}

$names = ['Van Der Berg', 'Von Neumann', 'Vanessa Le Roux', 'De La Cruz', 'Du Plessis',
    'Des Moines', 'Den Haag', 'La Fontaine', 'Le-Van', "Vanéé D\u{e9}u", 'Van_Der', 'Van1',
    'O\'Van', 'Dé La', 'Delarue', 'Lee', 'V', 'Van  Der'];
foreach ($names as $name) {
    echo '[', Particles::lower($name), "]\n";
}
foreach (['abx', 'abxy', 'cdx', 'aax', 'q', 'aq', 'Q', '1q', "\u{e9}q", 'cdxcdx  q'] as $text) {
    echo '[', marks($text), "]\n";
}
