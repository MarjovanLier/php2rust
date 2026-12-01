<x-layouts.site title="Not found">
    <h1>This page does not exist.</h1>
    <p>Go back to the <a href="{{ route('home') }}">start</a>.</p>
    <p>{{ url('/') }} {{ url('/about') }} {{ url('pages/a b') }} {{ url()->current() }}</p>
    <p>{{ asset('images/logo.png') }} {{ asset('/css/a b.css') }} {{ asset('') }}</p>
    @php
        $file = 'map.png';
    @endphp
    <p>{{ asset('images/' . $file) }} {{ url('pages/' . $file . '/') }}</p>
</x-layouts.site>
