@php
    // Computed and never read, as a layout drops an attribute that is no prop (P2R-762).
    $subject = isset($tag) ? $tag->name : 'every page';
@endphp
<!DOCTYPE html>
<title>Diary</title>
@if (isset($tag))
    <h1>Pages about {{ $tag->name }}</h1>
@else
    <h1>Diary</h1>
@endif
<ol>
    @forelse ($pages as $page)
        <li><a href="{{ route('pages.show', $page->slug) }}">{{ $page->title }}</a>@foreach ($page->tags as $pageTag) <span>{{ $pageTag->name }}</span>@endforeach</li>
    @empty
        <li>Nothing written yet.</li>
    @endforelse
</ol>
@if ($pages->hasPages())
    {{ $pages->links() }}
@endif
