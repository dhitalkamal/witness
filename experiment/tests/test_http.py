import gzip

import brotli

from exp.http import decode_body

HTML = b"<html><title>requests</title></html>"


def test_decode_body_passes_plain_html_through():
    assert decode_body(HTML) == HTML


def test_decode_body_unpacks_gzip():
    assert decode_body(gzip.compress(HTML)) == HTML


def test_decode_body_unpacks_brotli():
    # the archive returns some captures with their original brotli encoding
    assert decode_body(brotli.compress(HTML)) == HTML
