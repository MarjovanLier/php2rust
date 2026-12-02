<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Models\Letter;
use App\Models\Page;
use App\Models\Tag;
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

    public function index(): View
    {
        // @mago-expect analysis:non-documented-method,mixed-assignment,mixed-method-access,mixed-method-access,mixed-method-access -- written() is an Eloquent local scope, reached through Builder::__call
        $pages = Page::query()
            ->written()
            ->with('tags')
            ->orderByDesc('created_at')
            ->paginate(1);

        return view('pages.index', compact('pages'));
    }

    public function notes(): View
    {
        // @mago-expect analysis:non-documented-method,mixed-assignment,mixed-method-access,mixed-method-access -- noted() is an Eloquent local scope, reached through Builder::__call
        $pages = Page::query()
            ->noted()
            ->orderBy('title')
            ->paginate(5);

        return view('pages.index', compact('pages'));
    }

    public function letter(): View
    {
        $letter = Letter::query()->findOrFail(1);

        return view('pages.letter', compact('letter'));
    }

    public function tagged(string $slug): View
    {
        $tag = Tag::query()
            ->where('slug', $slug)
            ->firstOrFail();

        // @mago-expect analysis:non-documented-method,mixed-assignment,mixed-method-access,mixed-method-access -- noted() is an Eloquent local scope, reached through BelongsToMany::__call
        $pages = $tag->pages()
            ->noted()
            ->orderByDesc('title')
            ->paginate(1);

        return view('pages.index', compact('pages', 'tag'));
    }

    public function prices(): View
    {
        $page = Page::findBySlug('prices');

        return view('pages.page', ['page' => $page]);
    }
}
