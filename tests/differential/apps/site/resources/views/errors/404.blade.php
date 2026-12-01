<x-layouts.site title="Not found">
    <h1>This page does not exist.</h1>
    <p>Go back to the <a href="{{ route('home') }}">start</a>.</p>
    <p>{{ url('/') }} {{ url('/about') }} {{ url('pages/a b') }} {{ url()->current() }}</p>
    <p>{{ asset('images/logo.png') }} {{ asset('/css/a b.css') }} {{ asset('') }}</p>
    @php
        $file = 'map.png';
    @endphp
    <p>{{ asset('images/' . $file) }} {{ url('pages/' . $file . '/') }}</p>
    <p>{{ route('pages.show', 'a b/c?d#e%f+g&h@i:j;k,l=m!n*o|p~q') }} {{ route('pages.show', "\u{e9}t\u{e9}") }} {{ route('pages.show', '0') }}</p>
    <p>{!! __('pagination.next') !!} {{ __('pagination.previous') }} {{ __('Go to page :page', ['page' => 3]) }} {{ __('Pagination Navigation') }}</p>
</x-layouts.site>
