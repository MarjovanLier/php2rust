@props([
    'page' => null,
    'title' => 'Example',
    'crumbs' => [],
])

@php
    use App\Models\Page;

    $heading = $page instanceof Page ? $page->title : $title;
@endphp

<title>{{ $heading }}</title>
@foreach ($crumbs as $crumb)
    <link rel="crumb" href="{{ $crumb['url'] }}" title="{{ $crumb['name'] }}">
@endforeach
