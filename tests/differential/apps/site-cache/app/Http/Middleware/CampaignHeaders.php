<?php

declare(strict_types=1);

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

/**
 * Marks the pages that a campaign link opened, outside the response cache.
 */
final class CampaignHeaders
{
    /**
     * @param Closure(Request): Response $next
     */
    public function handle(Request $request, Closure $next): Response
    {
        $response = $next($request);

        $response->headers->set('X-Frame-Options', 'SAMEORIGIN');

        // The cache ignores the campaign key, so a stored page keeps the mark of its first
        // answer.
        if ($request->query->has('utm_source')) {
            $response->headers->set('X-Campaign', 'yes');
        }

        return $response;
    }
}
