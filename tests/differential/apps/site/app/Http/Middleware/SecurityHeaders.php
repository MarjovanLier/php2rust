<?php

declare(strict_types=1);

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

/**
 * Sets the security headers of every page the site answers.
 */
final class SecurityHeaders
{
    /**
     * @param Closure(Request): Response $next
     */
    public function handle(Request $request, Closure $next): Response
    {
        $response = $next($request);

        $response->headers->set('X-Content-Type-Options', 'nosniff');
        $response->headers->set('X-Frame-Options', 'SAMEORIGIN');
        // The host as the trusted proxy names it, for the access log.
        $response->headers->set('X-Served-Host', $request->getHost());

        // The server's own name is no business of the client.
        $response->headers->remove('X-Powered-By');
        $response->headers->remove('Server');

        if (app()->isProduction()) {
            $response->headers->set('Strict-Transport-Security', 'max-age=31536000; includeSubDomains');
        }

        $response->headers->set(
            'Content-Security-Policy',
            implode(' ', [
                "default-src 'self' https://example.test;",
                "img-src 'self' data: https:;",
                "frame-ancestors 'self';",
            ]),
        );

        return $response;
    }
}
