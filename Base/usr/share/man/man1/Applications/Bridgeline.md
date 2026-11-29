![Icon](/res/icons/16x16/app-browser.png)

## Name

Bridgeline - Exile OS web browser

[Open](launch:///bin/Bridgeline)

## Synopsis

```sh
$ Bridgeline [urls...]
```

## Description

Bridgeline is the configured web browser for Exile OS. It opens web addresses in tabs and is registered as the system handler for HTTP, HTTPS, and HTML content.

Bridgeline uses the system WebView components to display web content. Browser preferences, bookmarks, content-filter settings, and related browser data are managed by the browser application and its settings support.

## Arguments

-   `urls`: Optional list of addresses to open. When no address is supplied, Bridgeline opens its configured home page.

## Examples

```sh
$ Bridgeline
$ Bridgeline https://github.com/Bryanna-21/EXILE-OS
```

## See also

-   [Browser Settings](help://man/1/Applications/BrowserSettings)
