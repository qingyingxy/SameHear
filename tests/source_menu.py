"""Interact with the actual source button and its popup list."""
import json
from playwright.sync_api import Locator, expect


def choose_source(trigger: Locator, value: str) -> None:
    trigger.click()
    choice = trigger.page.locator(f'#app-options [role=option][data-id={json.dumps(value)}]')
    choice.click()
    expect(trigger).to_have_attribute("data-selected", value)
    expect(trigger).to_have_attribute("aria-expanded", "false")
