<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Models\Page;
use App\Models\Tag;
use Illuminate\Http\Response;

/**
 * The site's map for search engines: its fixed pages, its written pages and its tags.
 */
final class SitemapController extends Controller
{
    public function index(): Response
    {
        $urls = $this->buildUrls();

        $xml = $this->generateXml($urls);

        return response($xml, status: 200, headers: [
            'Content-Type' => 'application/xml',
        ]);
    }

    /**
     * @return list<array{loc: string, lastmod: string, changefreq: string, priority: string}>
     */
    private function buildUrls(): array
    {
        $urls = [];

        $urls[] = [
            'loc' => url('/'),
            'lastmod' => now()->toW3cString(),
            'changefreq' => 'weekly',
            'priority' => '1.0',
        ];

        $urls[] = [
            'loc' => route('about'),
            'lastmod' => now()->toW3cString(),
            'changefreq' => 'weekly',
            'priority' => '0.9',
        ];

        $pages = Page::query()
            ->whereNotNull('content')
            ->where('created_at', '<=', now())
            ->orderByDesc('created_at')
            ->get();

        foreach ($pages as $page) {
            $urls[] = [
                'loc' => route('pages.show', $page->slug),
                'lastmod' => $page->created_at->toW3cString(),
                'changefreq' => 'monthly',
                'priority' => '0.6',
            ];
        }

        $tags = Tag::query()->whereHas('pages')->get();

        foreach ($tags as $tag) {
            $urls[] = [
                'loc' => route('pages.written', $tag->slug),
                'lastmod' => now()->toW3cString(),
                'changefreq' => 'weekly',
                'priority' => '0.5',
            ];
        }

        return $urls;
    }

    /**
     * @param list<array{loc: string, lastmod: string, changefreq: string, priority: string}> $urls
     */
    private function generateXml(array $urls): string
    {
        $xml = '<?xml version="1.0" encoding="UTF-8"?>' . PHP_EOL;
        $xml .= '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">' . PHP_EOL;

        foreach ($urls as $url) {
            $xml .= '  <url>' . PHP_EOL;
            $xml .= '    <loc>' . htmlspecialchars($url['loc'], ENT_XML1, encoding: 'UTF-8') . '</loc>' . PHP_EOL;
            $xml .= '    <lastmod>' . $url['lastmod'] . '</lastmod>' . PHP_EOL;
            $xml .= '    <changefreq>' . $url['changefreq'] . '</changefreq>' . PHP_EOL;
            $xml .= '    <priority>' . $url['priority'] . '</priority>' . PHP_EOL;
            $xml .= '  </url>' . PHP_EOL;
        }

        $xml .= '</urlset>';

        return $xml;
    }
}
