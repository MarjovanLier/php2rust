@if ($paginator->hasPages())
<nav role="navigation" aria-label="{{ __('Pagination Navigation') }}">
@if ($paginator->onFirstPage())
<span aria-disabled="true">{!! __('pagination.previous') !!}</span>
@else
<a href="{{ $paginator->previousPageUrl() }}" rel="prev" aria-label="{{ __('pagination.previous') }}">{!! __('pagination.previous') !!}</a>
@endif
@foreach ($elements as $element)
@if (is_string($element))
<span aria-disabled="true">{{ $element }}</span>
@endif
@if (is_array($element))
@foreach ($element as $page => $url)
@if ($page == $paginator->currentPage())
<span aria-current="page">{{ $page }}</span>
@else
<a href="{{ $url }}" aria-label="{{ __('Go to page :page', ['page' => $page]) }}">{{ $page }}</a>
@endif
@endforeach
@endif
@endforeach
@if ($paginator->hasMorePages())
<a href="{{ $paginator->nextPageUrl() }}" rel="next" aria-label="{{ __('pagination.next') }}">{!! __('pagination.next') !!}</a>
@else
<span aria-disabled="true">{!! __('pagination.next') !!}</span>
@endif
</nav>
@endif
