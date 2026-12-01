<?php

declare(strict_types=1);

// Variables that hold documents: a map with a key's write, a list with appends, a spread,
// array_map() over a list, and a copy where a document goes into another. The last write
// to $page comes after its copy, so the key never reaches the output.

/**
 * @param list<array{name: string, url: string}> $crumbs
 */
function structured(string $root, string $title, ?string $published, array $crumbs): string
{
    $page = [
        '@type' => 'WebPage',
        '@id' => $root . '#page',
        'name' => $title,
        'isPartOf' => ['@id' => $root . '/#site'],
    ];

    if ($published !== null) {
        $page['datePublished'] = $published;
    }

    $services = [
        ['@type' => 'Service', '@id' => $root . '/#one', 'name' => 'One'],
        ['@type' => 'Service', '@id' => $root . '/#two', 'name' => 'Two'],
    ];

    $graph = [
        [
            '@type' => ['Organization', 'Business'],
            'size' => 12,
            'catalogue' => array_map(fn($service) => ['@id' => $service['@id']], $services),
        ],
        $page,
        ...$services,
    ];

    if (count($crumbs) > 0) {
        $items = [];
        foreach ($crumbs as $index => $crumb) {
            $items[] = [
                '@type' => 'ListItem',
                'position' => $index + 1,
                'name' => $crumb['name'],
                'item' => $crumb['url'],
            ];
        }
        $graph[] = ['@type' => 'BreadcrumbList', 'itemListElement' => $items];
        $page['breadcrumb'] = ['@id' => $root . '#crumbs'];
    }

    $json = json_encode([
        '@context' => 'https://schema.org',
        '@graph' => $graph,
    ], JSON_UNESCAPED_SLASHES | JSON_PRETTY_PRINT);

    return (string) $json;
}

function keyed(): string
{
    $empty = [];
    $map = ['b' => 1];
    $map['a'] = 2;
    $map['b'] = 3;

    return (string) json_encode(['empty' => $empty, 'map' => $map, 'list' => ['x']]);
}

echo structured('https://example.test', 'Home', null, []), "\n";
echo structured('https://example.test', 'Post', '2026-12-01', [['name' => 'Home', 'url' => '/'], ['name' => 'Post', 'url' => '/p']]), "\n";
echo keyed(), "\n";
