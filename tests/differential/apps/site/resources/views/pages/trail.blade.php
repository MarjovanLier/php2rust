@php
    $crumbs = [
        ['name' => 'Home', 'url' => route('home')],
        ['name' => 'Trail', 'url' => url('/trail')],
    ];
@endphp

<x-layouts.plain :crumbs="$crumbs">
    <p>A page with a trail.</p>
</x-layouts.plain>
