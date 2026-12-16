/** @jest-environment jsdom */
const fs = require('fs');
const path = require('path');

test('the calendar can reach February from the 31st in either direction', () => {
    const source = fs.readFileSync(path.join(__dirname, '../../../server/templates/calendar.js'), 'utf8');
    document.body.innerHTML = '<button id="prev-month"></button><button id="next-month"></button>' +
        '<div id="month-label"></div><div id="calendar-grid"></div>';
    const setDate = new Function('document', 'fetch', source +
        '\nreturn date => { currentDate = date; };')(document, () => new Promise(() => {}));
    document.dispatchEvent(new Event('DOMContentLoaded'));
    setDate(new Date(2026, 0, 31));
    document.getElementById('next-month').click();
    expect(document.getElementById('month-label').textContent).toBe('February 2026');
    setDate(new Date(2026, 2, 31));
    document.getElementById('prev-month').click();
    expect(document.getElementById('month-label').textContent).toBe('February 2026');
});
