<?php

declare(strict_types=1);

// Each use of a document variable lies outside the forms of P2R-891.
function mixedWrites(): string
{
    $mixed = ['a' => 1];
    $mixed[] = 2;

    return (string) json_encode($mixed);
}

function counted(): string
{
    $list = ['a'];
    $count = count($list);

    return (string) json_encode(['list' => $list, 'count' => $count]);
}

function typedMap(): string
{
    $list = [['id' => 'a']];

    return (string) json_encode(array_map(static fn(array $item): array => ['id' => $item['id']], $list));
}

function listKey(): string
{
    $list = ['a'];
    $list['k'] = 'b';

    return (string) json_encode($list);
}

echo mixedWrites(), counted(), typedMap(), listKey(), "\n";
