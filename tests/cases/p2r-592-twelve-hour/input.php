<?php

declare(strict_types=1);

function read(string $format, string $text): string
{
    $date = DateTime::createFromFormat($format, $text);
    if ($date instanceof DateTime) {
        return $date->format('Y-m-d H:i:s');
    }
    return 'false';
}

function write(string $time): string
{
    $date = DateTime::createFromFormat('!H:i', $time);
    if ($date instanceof DateTime) {
        return $date->format('h g A a|H G');
    }
    return 'false';
}

echo read('!h:i', '00:30'), ' ', read('!h:i', '12:30'), ' ', read('!h:i', '13:30'), ' ',
    read('!g:i', '9:30'), ' ', read('!g:i', '13:00'), "\n";
echo read('!h:i A', '12:30 AM'), ' ', read('!h:i A', '12:30 PM'), ' ', read('!h:i A', '01:30 PM'), ' ',
    read('!h:i a', '11:59 pm'), ' ', read('!h:i A', '01:30 a.m.'), ' ', read('!h:i A', '01:30 P.M.'), "\n";
echo read('!h:i A', '01:30 XM'), ' ', read('!h:i A', '01:30 A'), ' ', read('!A h:i', 'PM 01:30'), ' ',
    read('A h:i', 'PM 01:30'), ' ', read('!H:i A', '13:30 PM'), ' ', read('!h A', '00 PM'), "\n";
echo read('!h:i A', '01:30PM'), ' ', read('!h:i A', '01:30 a.m'), ' ', read('!h:i A', '01:30 am.'), ' ',
    read('!Y-m-d g:i a', '2024-02-29 3:04 pm'), ' ', read('!A', 'AM'), ' ', read('!h:i A A', '01:30 PM AM'), "\n";
foreach (['00:05', '01:05', '11:59', '12:00', '13:07', '23:59'] as $time) {
    echo write($time), "\n";
}
