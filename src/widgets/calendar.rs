//! Month calendar with today highlighted, optional week numbers and
//! previous/next month navigation (click the title to jump back to today).
use crate::config::WidgetConfig;
use gtk::glib;
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

struct Opts {
    monday_first: bool,
    other_months: bool,
    week_numbers: bool,
}

pub fn build(cfg: &WidgetConfig) -> gtk::Widget {
    let opts = Rc::new(Opts {
        monday_first: cfg.option("week_start") != "sunday",
        other_months: cfg.option_bool("show_other_months"),
        week_numbers: cfg.option_bool("show_week_numbers"),
    });

    let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
    root.add_css_class("calendar");

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let title_label = gtk::Label::new(None);
    title_label.add_css_class("cal-header");
    let title = gtk::Button::new();
    title.add_css_class("flat");
    title.set_child(Some(&title_label));
    title.set_hexpand(true);
    title.set_tooltip_text(Some("Back to today"));
    let prev = nav_button("go-previous-symbolic", "Previous month");
    let next = nav_button("go-next-symbolic", "Next month");
    if cfg.option_bool("show_nav") {
        header.append(&prev);
        header.append(&title);
        header.append(&next);
    } else {
        title.set_can_target(false);
        header.append(&title);
    }
    root.append(&header);

    let grid = gtk::Grid::new();
    grid.set_row_homogeneous(true);
    grid.set_column_homogeneous(true);
    grid.set_row_spacing(2);
    grid.set_column_spacing(2);
    grid.set_vexpand(true);
    grid.set_hexpand(true);
    root.append(&grid);

    // Months away from the current one.
    let offset = Rc::new(Cell::new(0i32));
    let today = Rc::new(Cell::new(0i32)); // day of year shown as "today"
    let refill = {
        let (grid, title, opts, offset, today) = (grid.clone(), title_label.clone(), opts.clone(), offset.clone(), today.clone());
        Rc::new(move || {
            let now = glib::DateTime::now_local().expect("local time");
            today.set(now.day_of_year());
            fill(&grid, &title, &now, offset.get(), &opts);
        })
    };
    for (button, delta) in [(&prev, -1), (&next, 1), (&title, 0)] {
        let (offset, refill) = (offset.clone(), refill.clone());
        button.connect_clicked(move |_| {
            offset.set(if delta == 0 { 0 } else { offset.get() + delta });
            refill();
        });
    }
    refill();

    // Roll over at midnight.
    super::every(&root, 30, move |_| {
        let day = glib::DateTime::now_local().map(|d| d.day_of_year()).unwrap_or(0);
        if day != today.get() {
            refill();
        }
    });
    root.upcast()
}

fn nav_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.add_css_class("flat");
    b.add_css_class("circular");
    b.set_tooltip_text(Some(tip));
    b
}

fn cell(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("cal-cell");
    for c in classes {
        l.add_css_class(c);
    }
    l.set_halign(gtk::Align::Center);
    l.set_valign(gtk::Align::Center);
    l
}

fn fill(grid: &gtk::Grid, title: &gtk::Label, now: &glib::DateTime, offset: i32, o: &Opts) {
    while let Some(c) = grid.first_child() {
        grid.remove(&c);
    }
    let Ok(first) = glib::DateTime::from_local(now.year(), now.month(), 1, 0, 0, 0.0)
        .and_then(|d| d.add_months(offset))
    else {
        return;
    };
    let month_label = first.format("%B %Y").map(|s| s.to_string()).unwrap_or_default();
    title.set_text(&month_label);

    let col0 = i32::from(o.week_numbers);
    // Day names, from a known Monday (2024-01-01).
    let monday = glib::DateTime::from_local(2024, 1, 1, 0, 0, 0.0).expect("valid date");
    for i in 0..7 {
        let day = monday.add_days(if o.monday_first { i } else { i + 6 }).expect("valid date");
        let name: String = day.format("%a").map(|s| s.to_string()).unwrap_or_default().chars().take(2).collect();
        grid.attach(&cell(&name, &["cal-dayname"]), col0 + i, 0, 1, 1);
    }

    // Column of the 1st: day_of_week is 1 = Monday … 7 = Sunday.
    let dow = first.day_of_week();
    let lead = if o.monday_first { dow - 1 } else { dow % 7 };
    let start = first.add_days(-lead).expect("valid date");
    let (y, m) = (first.year(), first.month());
    let is_today = |d: &glib::DateTime| d.year() == now.year() && d.day_of_year() == now.day_of_year();

    for row in 0..6 {
        let row_start = start.add_days(row * 7).expect("valid date");
        if row > 3 && (row_start.month() != m || row_start.year() != y) {
            break; // month ended
        }
        if o.week_numbers {
            // ISO week of the row's Thursday-anchored week.
            let week = row_start.add_days(if o.monday_first { 3 } else { 4 }).map_or(0, |d| d.week_of_year());
            grid.attach(&cell(&week.to_string(), &["cal-week"]), 0, row + 1, 1, 1);
        }
        for col in 0..7 {
            let d = row_start.add_days(col).expect("valid date");
            let in_month = d.month() == m && d.year() == y;
            if !in_month && !o.other_months {
                continue;
            }
            let mut classes = vec![];
            if !in_month {
                classes.push("cal-other");
            }
            if d.day_of_week() >= 6 {
                classes.push("cal-weekend");
            }
            if is_today(&d) {
                classes.push("cal-today");
            }
            grid.attach(&cell(&d.day_of_month().to_string(), &classes), col0 + col, row + 1, 1, 1);
        }
    }
}
