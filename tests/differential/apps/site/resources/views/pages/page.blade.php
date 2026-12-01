@php
    use App\Models\Page;
@endphp
<x-layouts.site title="Page">
    @if ($page instanceof Page)
        <h1>{{ $page->title }}</h1>
        <p>{{ $page->content ?? 'Coming soon.' }}</p>
        <time datetime="{{ $page->created_at->toIso8601String() }}">{{ $page->created_at->format('j F Y \a\t H:i') }}</time>
        <p>{{ $page->updated_at?->toW3cString() ?? 'never' }}</p>
        <div>{!! Str::markdown($page->content) !!}</div>
        <img src="{{ Storage::url('pages/' . $page->slug . '.png') }}" alt="">
        <ul>
            @foreach ($page->tags as $tag)
                <li>{{ $tag->name }}</li>
            @endforeach
        </ul>
    @else
        <p>This page is not written yet.</p>
    @endif
    @if (isset($note))
        <aside>{{ $note }}</aside>
    @endif
</x-layouts.site>
