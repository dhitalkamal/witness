from exp.classify import caught, classify, extract_version, facts, visible


def test_visible_matches_whole_version_tokens():
    assert visible({"1.2"}, "requests 1.2 released")
    assert not visible({"1.2"}, "requests 11.2.5 released")
    assert not visible(set(), "anything 1.2")


def test_visible_accepts_v_prefixed_versions():
    # packagist and github show versions as v13.40.0
    assert visible({"13.40.0"}, "laravel/framework v13.40.0")
    assert not visible({"13.40.0"}, "dev13.40.0")


def test_consistency_counts_v_prefixed_sightings():
    f = facts(extracted="13.40.0", title="laravel/framework", name="laravel/framework",
              page_text="v13.40.0 ... released v13.40.0")
    assert f["consistency"] is True


def test_extract_version_finds_first_version_token():
    assert extract_version("requests 2.34.2") == "2.34.2"
    assert extract_version("v13.40.0 latest") == "13.40.0"
    assert extract_version("8.1.4.1 (latest)") == "8.1.4.1"


def test_extract_version_none_when_no_version():
    assert extract_version("Download files") is None
    assert extract_version("") is None
    assert extract_version(None) is None


def test_extract_version_skips_lone_integers():
    assert extract_version("3 dependencies, version 1.2") == "1.2"


def test_classify_loud_when_nothing_matched():
    assert classify(matched=False, text=None, accepted={"1.0"}) == ("loud", None)


def test_classify_ok_when_value_accepted():
    assert classify(True, "pkg 1.0", {"1.0", "0.9"}) == ("ok", "1.0")


def test_classify_silent_when_wrong_value():
    assert classify(True, "pkg 0.8", {"1.0"}) == ("silent", "0.8")


def test_classify_silent_when_matched_text_has_no_version():
    # the script found an element and would happily return its text
    assert classify(True, "Download files", {"1.0"}) == ("silent", None)


def test_facts_all_pass_on_a_good_page():
    f = facts(extracted="2.0", title="requests - PyPI", name="requests",
              page_text="requests 2.0 ... Release files for requests 2.0")
    assert f == {"format": True, "identity": True, "consistency": True}
    assert not caught(f)


def test_facts_flag_garbage_text():
    f = facts(extracted=None, title="requests - PyPI", name="requests", page_text="Download files")
    assert f["format"] is False
    assert caught(f)


def test_facts_flag_wrong_page():
    f = facts(extracted="2.0", title="Page not found", name="requests", page_text="2.0 and 2.0")
    assert f["identity"] is False


def test_facts_flag_value_seen_only_once():
    # a dependency constraint like ">= 1.8.11" usually appears once on the page
    f = facts(extracted="1.8.11", title="rails", name="rails", page_text="rails 8.1 needs >= 1.8.11")
    assert f["consistency"] is False


def test_consistency_counts_whole_tokens_only():
    # "1.2" inside "11.2.5" must not count as a second sighting
    f = facts(extracted="1.2", title="x", name="x", page_text="x 1.2 and 11.2.5")
    assert f["consistency"] is False
