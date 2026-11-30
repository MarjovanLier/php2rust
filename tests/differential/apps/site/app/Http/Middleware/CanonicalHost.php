<?php

declare(strict_types=1);

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\RedirectResponse;
use Symfony\Component\HttpFoundation\Response;

/**
 * Keeps the demo site on one host and one spelling of each path.
 */
final class CanonicalHost
{
    private const HOME = 'example.test';

    /** @var list<string> The hosts that reach the site without a redirect. */
    private const KNOWN_HOSTS = ['example.test', 'localhost', '127.0.0.1'];

    /** @var list<string> The query parameters of pages the site no longer has. */
    private const GONE_PARAMETERS = ['page_id', 'p', 'preview'];

    /**
     * @param Closure(Request): Response $next
     */
    public function handle(Request $request, Closure $next): Response
    {
        if ($this->asksForGonePage($request)) {
            return response('', status: 410);
        }

        $path = $request->getPathInfo();
        if ($path !== '/' && str_ends_with($path, '/')) {
            return new RedirectResponse($this->trimmedUrl($request, $path), 301);
        }

        // Behind a proxy the client's host is the forwarded one.
        $seen = $request->headers->get('X-Forwarded-Host') ?? $request->getHost();
        if ($this->isKnown($seen)) {
            return $next($request);
        }

        return new RedirectResponse('https://' . self::HOME . $request->getRequestUri(), 301);
    }

    private function asksForGonePage(Request $request): bool
    {
        foreach (self::GONE_PARAMETERS as $name) {
            if ($request->query->has($name)) {
                return true;
            }
        }

        return false;
    }

    private function trimmedUrl(Request $request, string $path): string
    {
        $query = $request->getQueryString();

        return 'https://' . self::HOME . rtrim($path, characters: '/') . ($query ? '?' . $query : '');
    }

    private function isKnown(string $host): bool
    {
        // An address reaches the site directly, for checks from inside the network.
        return in_array($host, self::KNOWN_HOSTS, strict: true) || filter_var($host, FILTER_VALIDATE_IP) !== false;
    }
}
