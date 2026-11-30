<?php

declare(strict_types=1);

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\RedirectResponse;
use Symfony\Component\HttpFoundation\Response;

/**
 * Sends every request to the one host the site answers on.
 *
 * - another host of the site goes to the canonical host;
 * - a path with a trailing slash goes to the path without it;
 * - a query parameter of the former platform answers 410 Gone.
 */
final class CanonicalHost
{
    private const CANONICAL_HOST = 'example.test';

    private const ALLOWED_HOSTS = [
        'example.test',
        'localhost',
        '127.0.0.1',
    ];

    /** @var list<string> The query parameters of the former platform. */
    private const RETIRED_QUERY_PARAMETERS = [
        'page_id',
        'p',
        'preview',
    ];

    /**
     * @param Closure(Request): Response $next
     */
    public function handle(Request $request, Closure $next): Response
    {
        foreach (self::RETIRED_QUERY_PARAMETERS as $parameter) {
            if ($request->query->has($parameter)) {
                return response('', status: 410);
            }
        }

        // A proxy names the host the client asked for; without one, the Host header does.
        $host = $request->headers->get('X-Forwarded-Host') ?? $request->getHost();

        $path = $request->getPathInfo();
        if ($path !== '/' && str_ends_with($path, '/')) {
            $canonicalPath = rtrim($path, characters: '/');
            $query = $request->getQueryString();
            $canonicalUrl = 'https://' . self::CANONICAL_HOST . $canonicalPath . ($query ? '?' . $query : '');

            return new RedirectResponse($canonicalUrl, 301);
        }

        if ($this->isAllowedHost($host)) {
            return $next($request);
        }

        $canonicalUrl = 'https://' . self::CANONICAL_HOST . $request->getRequestUri();

        return new RedirectResponse($canonicalUrl, 301);
    }

    private function isAllowedHost(string $host): bool
    {
        if (in_array($host, self::ALLOWED_HOSTS, strict: true)) {
            return true;
        }

        // Any address reaches the site directly, for checks from inside the network.
        if (filter_var($host, FILTER_VALIDATE_IP) !== false) {
            return true;
        }

        return false;
    }
}
