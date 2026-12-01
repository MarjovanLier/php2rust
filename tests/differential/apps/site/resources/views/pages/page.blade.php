<x-layouts.site title="Page">
    @if ($page)
        <h1>{{ $page->title }}</h1>
        <p>{{ $page->content ?? 'Coming soon.' }}</p>
    @else
        <p>This page is not written yet.</p>
    @endif
</x-layouts.site>
