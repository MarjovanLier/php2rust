@php
    use App\Models\Page;
@endphp
<x-layouts.site title="Page">
    @if ($page instanceof Page)
        <h1>{{ $page->title }}</h1>
        <p>{{ $page->content ?? 'Coming soon.' }}</p>
    @else
        <p>This page is not written yet.</p>
    @endif
    @if (isset($note))
        <aside>{{ $note }}</aside>
    @endif
</x-layouts.site>
