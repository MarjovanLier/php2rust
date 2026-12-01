<x-layouts.site title="About <us>">
    <h1>About</h1>
    @php
        $topics = ['notes', 'links & tools'];
        $count = count($topics);
        /** @var list<string> $archive */
        $archive = [];
    @endphp

    @if ($count > 2)
        <p>Many topics.</p>
    @elseif ($count === 2)
        <p>Two topics.</p>
    @else
        <p>Few topics.</p>
    @endif
    <ul>
    @foreach ($topics as $topic)
        <li><x-note :note="$topic" label="Topic" /></li>
    @endforeach
    </ul>
    <x-note :note="strtoupper($topics[0])" />
    @forelse ($archive as $old)
        <p>{{ $old }}</p>
    @empty
        <p>No archive yet.</p>
    @endforelse
    @unless ($count === 0)<p>Written @@if needed, mail a@example.test.</p>@endunless

    <p>Back to the <a href="{{ route('home') }}">start</a>.</p>
</x-layouts.site>
