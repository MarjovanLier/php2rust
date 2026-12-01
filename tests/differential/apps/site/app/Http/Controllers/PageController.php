<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Models\Page;
use Illuminate\Contracts\View\View;

/**
 * The pages an editor writes, each found by its slug.
 */
final class PageController extends Controller
{
    public function hours(): View
    {
        $page = Page::findBySlug('opening-hours');

        return view('pages.page', compact('page'));
    }

    public function noted(): View
    {
        $page = Page::findBySlug('opening-hours');
        $note = 'Closed on public holidays, see ' . url('/hours') . ' and ' . asset('images/map.png') . '.';

        return view('pages.page', compact('page', 'note'));
    }

    public function show(string $slug): View
    {
        $page = Page::findBySlug($slug);

        return view('pages.page', compact('page'));
    }

    public function written(string $slug): View
    {
        // @mago-expect analysis:non-documented-method,mixed-assignment,mixed-method-access,mixed-method-access -- written() is an Eloquent local scope, reached through Builder::__call
        $page = Page::query()
            ->written()
            ->where('slug', $slug)
            ->with('tags')
            ->firstOrFail();

        return view('pages.page', compact('page'));
    }

    public function prices(): View
    {
        $page = Page::findBySlug('prices');

        return view('pages.page', ['page' => $page]);
    }
}
